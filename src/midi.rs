//! Live MIDI input.
//!
//! Latency path: the OS MIDI callback (WinMM on Windows) runs on its own thread. It stamps each
//! message with `Instant::now()`, forwards it *directly* to the audio thread (no hop through the
//! render loop) and queues a copy for the renderer, which drains the queue right before it builds
//! each frame. A background thread rescans ports every 2 s, so unplugging/replugging just works.

use crate::audio::AudioTx;
use midir::{Ignore, MidiInput, MidiInputConnection, MidiOutput};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug)]
pub struct RawMidi {
    pub t: Instant,
    pub bytes: [u8; 3],
    pub len: u8,
    /// played by someone else in a Play together room
    pub remote: bool,
}

pub struct MidiHub {
    pub rx: Receiver<RawMidi>,
    /// Events from other sources (the computer keyboard) join the same stream as a MIDI keyboard.
    pub inject: Sender<RawMidi>,
    pub status: Arc<Mutex<Vec<String>>>,
    filter: Arc<Mutex<String>>,
    rescan: Arc<AtomicBool>,
}

impl MidiHub {
    pub fn start(filter: &str, audio: AudioTx, play_live: Arc<AtomicBool>) -> Self {
        let (tx, rx) = channel();
        let inject = tx.clone();
        let status = Arc::new(Mutex::new(Vec::new()));
        let filter = Arc::new(Mutex::new(filter.to_lowercase()));
        let rescan = Arc::new(AtomicBool::new(true));
        {
            let status = status.clone();
            let filter = filter.clone();
            let rescan = rescan.clone();
            std::thread::Builder::new()
                .name("midi-scan".into())
                .spawn(move || scan_loop(tx, audio, play_live, status, filter, rescan))
                .expect("spawn midi thread");
        }
        Self { rx, inject, status, filter, rescan }
    }

    pub fn set_filter(&self, f: &str) {
        let f = f.to_lowercase();
        let mut cur = self.filter.lock().unwrap();
        if *cur != f {
            *cur = f;
            self.rescan.store(true, Ordering::Relaxed);
        }
    }

    pub fn force_rescan(&self) {
        self.rescan.store(true, Ordering::Relaxed);
    }
}

fn scan_loop(
    tx: Sender<RawMidi>,
    audio: AudioTx,
    play_live: Arc<AtomicBool>,
    status: Arc<Mutex<Vec<String>>>,
    filter: Arc<Mutex<String>>,
    rescan: Arc<AtomicBool>,
) {
    let mut conns: Vec<MidiInputConnection<()>> = Vec::new();
    let mut connected: Vec<String> = Vec::new();
    let mut winmm_names: Vec<String> = Vec::new();
    // Bluetooth inputs (Windows): the same keyboard can't come through twice
    let dedup = Arc::new(crate::midi_ble::Dedup::default());
    let ble_on = Arc::new(AtomicBool::new(false));
    #[cfg(windows)]
    let mut ble = crate::midi_ble::Ble::new();
    #[cfg(windows)]
    let mut ble_names: Vec<String> = Vec::new();
    #[cfg_attr(not(windows), allow(unused))]
    let mut tick = 0u32;
    loop {
        #[cfg_attr(not(windows), allow(unused_assignments))]
        {
            tick += 1;
        }
        let f = filter.lock().unwrap().clone();
        let wanted: Vec<String> = match MidiInput::new("piano-viz-scan") {
            Ok(mi) => mi
                .ports()
                .iter()
                .filter_map(|p| mi.port_name(p).ok())
                .filter(|n| f.is_empty() || n.to_lowercase().contains(&f))
                .collect(),
            Err(_) => vec![],
        };
        if rescan.swap(false, Ordering::Relaxed) || wanted != connected {
            conns.clear(); // closes old connections
            connected.clear();
            let mut names = Vec::new();
            for name in &wanted {
                let Ok(mut mi) = MidiInput::new("piano-viz") else { continue };
                mi.ignore(Ignore::All); // drop sysex, clock, active sensing
                let Some(port) = mi.ports().into_iter().find(|p| mi.port_name(p).ok().as_deref() == Some(name)) else {
                    continue;
                };
                let tx = tx.clone();
                let audio = audio.clone();
                let play_live = play_live.clone();
                let dedup = dedup.clone();
                let ble_on = ble_on.clone();
                let res = mi.connect(
                    &port,
                    "piano-viz-in",
                    move |_ts, msg, _| {
                        let t = Instant::now();
                        if msg.is_empty() || msg.len() > 3 {
                            return;
                        }
                        let mut bytes = [0u8; 3];
                        bytes[..msg.len()].copy_from_slice(msg);
                        if ble_on.load(Ordering::Relaxed) && !dedup.first(t, bytes, 0) {
                            return;
                        }
                        if crate::piano_key::CATCHER.catch(bytes, t) {
                            return;
                        }
                        let bytes = crate::half::from_keyboard(bytes);
                        let ev = RawMidi { t, bytes, len: msg.len() as u8, remote: false };
                        if play_live.load(Ordering::Relaxed) {
                            audio.midi(bytes); // audio first: it is what you hear
                        }
                        crate::net::tap(bytes);
                        let _ = tx.send(ev);
                    },
                    (),
                );
                match res {
                    Ok(c) => {
                        conns.push(c);
                        names.push(name.clone());
                    }
                    Err(e) => {
                        crate::log!("MIDI: could not open '{name}': {e} (is another app using it?)");
                        names.push(format!("{name} (busy)"));
                    }
                }
            }
            if names.is_empty() {
                crate::log!("MIDI: no input devices found; still looking...");
            } else {
                crate::log!("MIDI inputs: {}", names.join(", "));
            }
            connected = wanted;
            winmm_names = names.clone();
            *status.lock().unwrap() = names;
            #[cfg(windows)]
            {
                ble_names.clear();
            }
        }
        #[cfg(windows)]
        if tick % 2 == 1 {
            let make = || -> Box<dyn Fn(&[u8]) + Send + Sync> {
                let (tx, audio, play_live, dedup) = (tx.clone(), audio.clone(), play_live.clone(), dedup.clone());
                Box::new(move |msg: &[u8]| {
                    let t = Instant::now();
                    let mut bytes = [0u8; 3];
                    bytes[..msg.len()].copy_from_slice(msg);
                    if bytes[0] < 0x80 || bytes[0] >= 0xF0 || !dedup.first(t, bytes, 1) {
                        return; // running status, sysex, clock and sensing are not used
                    }
                    if crate::piano_key::CATCHER.catch(bytes, t) {
                        return;
                    }
                    let bytes = crate::half::from_keyboard(bytes);
                    if play_live.load(Ordering::Relaxed) {
                        audio.midi(bytes);
                    }
                    crate::net::tap(bytes);
                    let _ = tx.send(RawMidi { t, bytes, len: msg.len() as u8, remote: false });
                })
            };
            let skip: Vec<String> = connected.clone();
            ble.scan(&skip, &f, &make);
            let now = ble.names();
            ble_on.store(!now.is_empty(), Ordering::Relaxed);
            if now != ble_names {
                let mut all = winmm_names.clone();
                all.extend(now.iter().cloned());
                *status.lock().unwrap() = all;
                ble_names = now;
            }
        }
        let _ = (&winmm_names, &ble_on);
        std::thread::sleep(Duration::from_millis(2000));
    }
}

/// Optional MIDI output used to mirror file playback to an external device.
/// MIDI output that never blocks the caller: messages go through a bounded queue to a thread
/// that owns the port. Some drivers (Bluetooth MIDI especially) block while their buffer is full;
/// before this, that froze the whole frame loop and left notes stuck in the synth.
pub struct MidiOut {
    tx: std::sync::mpsc::SyncSender<([u8; 3], u8)>,
    dropped: u32,
}

impl MidiOut {
    pub fn send(&mut self, b: &[u8]) {
        let mut a = [0u8; 3];
        let n = b.len().min(3);
        a[..n].copy_from_slice(&b[..n]);
        if self.tx.try_send((a, n as u8)).is_err() {
            self.dropped += 1;
            if self.dropped == 1 || self.dropped % 1000 == 0 {
                crate::log!("MIDI output is falling behind; dropped {} messages", self.dropped);
            }
        }
    }
}

pub fn open_output(filter: &str) -> Option<MidiOut> {
    if filter.is_empty() {
        return None;
    }
    let f = filter.to_lowercase();
    let mo = MidiOutput::new("piano-viz-out").ok()?;
    let port = mo
        .ports()
        .into_iter()
        .find(|p| mo.port_name(p).map(|n| n.to_lowercase().contains(&f)).unwrap_or(false))?;
    let name = mo.port_name(&port).unwrap_or_default();
    match mo.connect(&port, "piano-viz-out") {
        Ok(mut c) => {
            crate::log!("MIDI playback output: {name}");
            let (tx, rx) = std::sync::mpsc::sync_channel::<([u8; 3], u8)>(8192);
            std::thread::Builder::new()
                .name("midi-out".into())
                .spawn(move || {
                    while let Ok((b, n)) = rx.recv() {
                        let _ = c.send(&b[..n as usize]);
                    }
                    c.close();
                })
                .ok()?;
            Some(MidiOut { tx, dropped: 0 })
        }
        Err(e) => {
            crate::log!("MIDI output '{name}' failed: {e}");
            None
        }
    }
}
