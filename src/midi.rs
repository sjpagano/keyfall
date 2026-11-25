//! Live MIDI input.
//!
//! Latency path: the OS MIDI callback (WinMM on Windows) runs on its own thread. It stamps each
//! message with `Instant::now()`, forwards it *directly* to the audio thread (no hop through the
//! render loop) and queues a copy for the renderer, which drains the queue right before it builds
//! each frame. A background thread rescans ports every 2 s, so unplugging/replugging just works.

use crate::audio::AudioTx;
use midir::{Ignore, MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug)]
pub struct RawMidi {
    pub t: Instant,
    pub bytes: [u8; 3],
    pub len: u8,
}

pub struct MidiHub {
    pub rx: Receiver<RawMidi>,
    pub status: Arc<Mutex<Vec<String>>>,
    filter: Arc<Mutex<String>>,
    rescan: Arc<AtomicBool>,
}

impl MidiHub {
    pub fn start(filter: &str, audio: AudioTx, play_live: Arc<AtomicBool>) -> Self {
        let (tx, rx) = channel();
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
        Self { rx, status, filter, rescan }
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
    loop {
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
                        let ev = RawMidi { t, bytes, len: msg.len() as u8 };
                        if play_live.load(Ordering::Relaxed) {
                            audio.midi(bytes); // audio first: it is what you hear
                        }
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
            *status.lock().unwrap() = names;
        }
        std::thread::sleep(Duration::from_millis(2000));
    }
}

/// Optional MIDI output used to mirror file playback to an external device.
pub fn open_output(filter: &str) -> Option<MidiOutputConnection> {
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
        Ok(c) => {
            crate::log!("MIDI playback output: {name}");
            Some(c)
        }
        Err(e) => {
            crate::log!("MIDI output '{name}' failed: {e}");
            None
        }
    }
}
