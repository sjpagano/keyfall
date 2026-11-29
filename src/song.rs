//! MIDI file loading/playback and recording to .mid.

use midly::{live::LiveEvent, Format, Header, MetaMessage, MidiMessage, Smf, Timing, TrackEvent, TrackEventKind};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug)]
pub struct SongEvent {
    pub t: f64,
    pub bytes: [u8; 3],
    /// Index of the MIDI track this came from (used to tell the hands apart).
    pub track: u8,
}

#[derive(Clone, Copy, Debug)]
pub struct SongNote {
    pub pitch: u8,
    pub vel: u8,
    pub ch: u8,
    pub track: u8,
    pub start: f64,
    pub end: f64,
}

#[derive(Clone)]
pub struct Song {
    pub name: String,
    pub events: Vec<SongEvent>,
    pub notes: Vec<SongNote>, // sorted by start
    pub duration: f64,
}

impl Song {
    pub fn load(path: &Path) -> Result<Song, String> {
        let data = std::fs::read(path).map_err(|e| e.to_string())?;
        let smf = Smf::parse(&data).map_err(|e| e.to_string())?;
        // Merge all tracks into (tick, order, kind) and walk them with a shared tempo map.
        let mut all: Vec<(u64, usize, TrackEventKind, u8)> = Vec::new();
        for (ti, track) in smf.tracks.iter().enumerate() {
            let mut tick = 0u64;
            for ev in track {
                tick += ev.delta.as_int() as u64;
                all.push((tick, all.len(), ev.kind, ti.min(255) as u8));
            }
        }
        all.sort_by_key(|e| (e.0, e.1));
        let (mut sec_per_tick, metrical_ppq) = match smf.header.timing {
            Timing::Metrical(ppq) => (0.5 / ppq.as_int() as f64, Some(ppq.as_int() as f64)),
            Timing::Timecode(fps, sub) => (1.0 / (fps.as_f32() as f64 * sub as f64), None),
        };
        let mut t = 0.0;
        let mut last_tick = 0u64;
        let mut events = Vec::new();
        for (tick, _, kind, track) in all {
            t += (tick - last_tick) as f64 * sec_per_tick;
            last_tick = tick;
            match kind {
                TrackEventKind::Meta(MetaMessage::Tempo(us)) if us.as_int() > 0 => {
                    if let Some(ppq) = metrical_ppq {
                        sec_per_tick = us.as_int() as f64 / 1e6 / ppq;
                    }
                }
                TrackEventKind::Midi { channel, message } => {
                    let mut buf = Vec::with_capacity(3);
                    let ev = LiveEvent::Midi { channel, message };
                    if ev.write(&mut buf).is_ok() && !buf.is_empty() {
                        let mut bytes = [0u8; 3];
                        let n = buf.len().min(3);
                        bytes[..n].copy_from_slice(&buf[..n]);
                        events.push(SongEvent { t, bytes, track });
                    }
                }
                _ => {}
            }
        }
        let name = path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        Ok(Song::from_events(name, events, t))
    }

    /// Build a song from time-sorted events (e.g. a clip of live playing).
    pub fn from_events(name: String, events: Vec<SongEvent>, duration: f64) -> Song {
        let t = duration;
        // Pair note on/off into notes.
        let mut open: Vec<Vec<(f64, u8, u8)>> = vec![Vec::new(); 16 * 128];
        let mut notes = Vec::new();
        for e in &events {
            let (st, d1, d2) = (e.bytes[0], e.bytes[1], e.bytes[2]);
            let ch = st & 0x0F;
            let idx = ch as usize * 128 + (d1 & 0x7F) as usize;
            match st & 0xF0 {
                0x90 if d2 > 0 => open[idx].push((e.t, d2, e.track)),
                0x80 | 0x90 => {
                    if !open[idx].is_empty() {
                        let (s, v, track) = open[idx].remove(0);
                        notes.push(SongNote { pitch: d1, vel: v, ch, track, start: s, end: e.t.max(s + 0.02) });
                    }
                }
                _ => {}
            }
        }
        for (idx, o) in open.iter().enumerate() {
            for &(s, v, track) in o {
                notes.push(SongNote { pitch: (idx % 128) as u8, vel: v, ch: (idx / 128) as u8, track, start: s, end: t.max(s + 0.1) });
            }
        }
        notes.sort_by(|a, b| a.start.partial_cmp(&b.start).unwrap());
        Song { name, events, notes, duration: t }
    }
}

pub struct Player {
    pub song: Song,
    pub pos: f64,
    pub playing: bool,
    next: usize,
}

impl Player {
    pub fn new(song: Song, lead_in: f64) -> Self {
        Self { song, pos: -lead_in, playing: true, next: 0 }
    }

    /// Advance by dt (already scaled by speed), never past `limit`. Returns the events that became due.
    pub fn advance(&mut self, dt: f64, limit: f64, out: &mut Vec<SongEvent>) {
        if !self.playing {
            return;
        }
        self.pos = (self.pos + dt).min(limit.max(self.pos));
        while self.next < self.song.events.len() && self.song.events[self.next].t <= self.pos {
            out.push(self.song.events[self.next]);
            self.next += 1;
        }
    }

    pub fn finished(&self) -> bool {
        self.pos > self.song.duration + 1.0
    }

    pub fn seek(&mut self, t: f64) {
        self.pos = t.max(-10.0).min(self.song.duration + 1.0);
        self.next = self.song.events.partition_point(|e| e.t < self.pos);
    }

    /// Controller state (pedal etc.) to re-send after a seek so sound matches the new position.
    pub fn controller_state(&self) -> Vec<[u8; 3]> {
        let mut last: std::collections::HashMap<(u8, u8), [u8; 3]> = Default::default();
        for e in &self.song.events[..self.next] {
            let st = e.bytes[0] & 0xF0;
            if st == 0xB0 || st == 0xC0 {
                last.insert((e.bytes[0], if st == 0xB0 { e.bytes[1] } else { 0 }), e.bytes);
            }
        }
        last.into_values().collect()
    }
}

pub struct Recorder {
    start: std::time::Instant,
    events: Vec<(f64, [u8; 3], u8)>,
}

impl Recorder {
    pub fn start() -> Self {
        Self { start: std::time::Instant::now(), events: Vec::new() }
    }

    pub fn push(&mut self, t: std::time::Instant, bytes: [u8; 3], len: u8) {
        let secs = t.saturating_duration_since(self.start).as_secs_f64();
        self.events.push((secs, bytes, len));
    }

    pub fn save(self, folder: &Path) -> Result<PathBuf, String> {
        std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let path = folder.join(format!("recording-{stamp}.mid"));
        save_midi(&path, &self.events)?;
        Ok(path)
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }
}

/// Write (seconds, bytes, length) events as a type 0 MIDI file at 120 BPM.
pub fn save_midi(path: &Path, events: &[(f64, [u8; 3], u8)]) -> Result<(), String> {
    {
        // 120 BPM, 480 PPQ => 960 ticks per second.
        let mut track: Vec<TrackEvent> = vec![TrackEvent {
            delta: 0.into(),
            kind: TrackEventKind::Meta(MetaMessage::Tempo(500_000.into())),
        }];
        let mut last_tick = 0u64;
        for (t, b, len) in events {
            let Ok(LiveEvent::Midi { channel, message }) = LiveEvent::parse(&b[..*len as usize]) else { continue };
            let tick = (t * 960.0).round() as u64;
            let delta = (tick.saturating_sub(last_tick)).min(0x0FFF_FFFF) as u32;
            last_tick = tick;
            let message: MidiMessage = message;
            track.push(TrackEvent { delta: delta.into(), kind: TrackEventKind::Midi { channel, message } });
        }
        track.push(TrackEvent { delta: 0.into(), kind: TrackEventKind::Meta(MetaMessage::EndOfTrack) });
        let smf = Smf { header: Header::new(Format::SingleTrack, Timing::Metrical(480.into())), tracks: vec![track] };
        smf.save(path).map_err(|e| e.to_string())?;
        Ok(())
    }
}
