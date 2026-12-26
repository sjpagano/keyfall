//! MIDI file loading/playback and recording to .mid.

use midly::{live::LiveEvent, Format, Header, MetaMessage, MidiMessage, Smf, Timing, TrackEvent, TrackEventKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;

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
    /// Finger number (1 thumb .. 5 little finger), 0 when unknown.
    pub finger: u8,
}

#[derive(Clone)]
pub struct Song {
    pub name: String,
    pub events: Vec<SongEvent>,
    pub notes: Vec<SongNote>, // sorted by start
    pub duration: f64,
    /// Beat times from the file's tempo map and time signature: (seconds, is the first beat
    /// of a bar). Empty when the file has no musical timing (e.g. a clip of live playing).
    pub beats: Vec<(f64, bool)>,
    /// Printed music for the sheet-music page (None when the file has no musical timing).
    pub score: Option<Arc<crate::score::Score>>,
    /// The finger numbers came with the file (otherwise they were worked out).
    pub file_fingers: bool,
}

impl Song {
    pub fn load(path: &Path) -> Result<Song, String> {
        if crate::musicxml::is_musicxml(path) {
            return crate::musicxml::load(path);
        }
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
        // tempo map (tick, seconds at that tick, seconds per tick) and time signatures (tick, num, den)
        let mut tempo: Vec<(u64, f64, f64)> = vec![(0, 0.0, sec_per_tick)];
        let mut sigs: Vec<(u64, u32, u32)> = vec![(0, 4, 4)];
        let mut keys: Vec<(u64, i8)> = Vec::new();
        for (tick, _, kind, track) in all {
            t += (tick - last_tick) as f64 * sec_per_tick;
            last_tick = tick;
            match kind {
                TrackEventKind::Meta(MetaMessage::Tempo(us)) if us.as_int() > 0 => {
                    if let Some(ppq) = metrical_ppq {
                        sec_per_tick = us.as_int() as f64 / 1e6 / ppq;
                        tempo.push((tick, t, sec_per_tick));
                    }
                }
                TrackEventKind::Meta(MetaMessage::TimeSignature(num, den_pow, _, _)) if num > 0 => {
                    sigs.retain(|x| x.0 != tick);
                    sigs.push((tick, num as u32, 1u32 << den_pow.min(5)));
                }
                TrackEventKind::Meta(MetaMessage::KeySignature(sf, _minor)) => {
                    keys.retain(|x| x.0 != tick);
                    keys.push((tick, sf));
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
        let mut song = Song::from_events(name, events, t);
        if let Some(ppq) = metrical_ppq {
            song.beats = beat_grid(ppq as u64, &tempo, &sigs, last_tick);
            // printed music and fingering, worked out from the beat grid
            let clock = crate::score::Clock::from_map(tempo.iter().map(|&(tk, s, spt)| (tk as f64 / ppq, s, spt * ppq)).collect());
            let sigs_q: Vec<(f64, u32, u32)> = sigs.iter().map(|&(tk, n, d)| (tk as f64 / ppq, n, d)).collect();
            let keys_q: Vec<(f64, i8)> = keys.iter().map(|&(tk, k)| (tk as f64 / ppq, k)).collect();
            let upper = crate::learn::auto_upper(&song);
            let title = crate::library::title(path);
            song.score = crate::score::from_midi(&title, &song.notes, &clock, &sigs_q, &keys_q, &upper).map(Arc::new);
            crate::fingering::auto(&mut song.notes, &upper);
        }
        Ok(song)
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
                        notes.push(SongNote { pitch: d1, vel: v, ch, track, start: s, end: e.t.max(s + 0.02), finger: 0 });
                    }
                }
                _ => {}
            }
        }
        for (idx, o) in open.iter().enumerate() {
            for &(s, v, track) in o {
                notes.push(SongNote { pitch: (idx % 128) as u8, vel: v, ch: (idx / 128) as u8, track, start: s, end: t.max(s + 0.1), finger: 0 });
            }
        }
        notes.sort_by(|a, b| a.start.partial_cmp(&b.start).unwrap());
        Song::from_parts(name, events, notes, t, Vec::new())
    }

    /// The song `k` semitones higher (or lower). Notes pushed off the keyboard are dropped.
    pub fn transposed(&self, k: i32) -> Song {
        if k == 0 {
            return self.clone();
        }
        let mut out = self.clone();
        let ok = |p: u8| (0..=127).contains(&(p as i32 + k));
        out.events.retain(|e| !matches!(e.bytes[0] & 0xF0, 0x80 | 0x90 | 0xA0) || ok(e.bytes[1]));
        for e in &mut out.events {
            if matches!(e.bytes[0] & 0xF0, 0x80 | 0x90 | 0xA0) {
                e.bytes[1] = (e.bytes[1] as i32 + k) as u8;
            }
        }
        // keep note indices (the sheet music points at them): park unplayable notes out of the way
        for n in &mut out.notes {
            n.pitch = (n.pitch as i32 + k).clamp(0, 127) as u8;
        }
        out.score = self.score.as_ref().map(|sc| Arc::new(crate::score::transpose(sc, k)));
        out
    }

    pub fn from_parts(name: String, events: Vec<SongEvent>, notes: Vec<SongNote>, duration: f64, beats: Vec<(f64, bool)>) -> Song {
        Song { name, events, notes, duration, beats, score: None, file_fingers: false }
    }
}

fn beat_grid(ppq: u64, tempo: &[(u64, f64, f64)], sigs: &[(u64, u32, u32)], end_tick: u64) -> Vec<(f64, bool)> {
    let secs = |tick: u64| -> f64 {
        let i = tempo.partition_point(|x| x.0 <= tick).max(1) - 1;
        let (t0, s0, spt) = tempo[i];
        s0 + (tick - t0) as f64 * spt
    };
    let mut out = Vec::new();
    let mut tick = 0u64;
    let mut in_bar = 0u32;
    let mut si = 0usize;
    let end = end_tick + ppq * 8;
    while tick <= end && out.len() < 200_000 {
        while si + 1 < sigs.len() && sigs[si + 1].0 <= tick {
            si += 1;
            in_bar = 0;
        }
        let (_, num, den) = sigs[si];
        out.push((secs(tick), in_bar == 0));
        in_bar = (in_bar + 1) % num.max(1);
        tick += (ppq * 4 / den.max(1) as u64).max(1);
    }
    out
}

pub struct Player {
    pub song: Song,
    pub pos: f64,
    pub playing: bool,
    next: usize,
    /// every key the song plays, a bit each
    keys: u128,
}

impl Player {
    pub fn new(song: Song, lead_in: f64) -> Self {
        let keys = song.notes.iter().fold(0, |k, n| k | 1u128 << (n.pitch & 0x7F));
        Self { song, pos: -lead_in, playing: true, next: 0, keys }
    }

    /// Does the song play this key anywhere?
    pub fn plays(&self, pitch: u8) -> bool {
        self.keys >> (pitch & 0x7F) & 1 == 1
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beat_grid_from_file() {
        let p = std::env::temp_dir().join(format!("pv-beats-{}.mid", std::process::id()));
        save_midi(&p, &[(0.0, [0x90, 60, 90], 3), (3.0, [0x80, 60, 0], 3)]).unwrap();
        let s = Song::load(&p).unwrap();
        let _ = std::fs::remove_file(&p);
        // 120 BPM in 4/4: a beat every 0.5 s, a bar every 2 s
        assert!((s.beats[1].0 - 0.5).abs() < 1e-6);
        assert!(s.beats[0].1 && !s.beats[1].1 && s.beats[4].1);
        assert!(s.beats.last().unwrap().0 >= 3.0);
    }
}
