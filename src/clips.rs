//! Instant replay: the last few minutes of what you played are always kept in memory. Take a
//! clip, trim it, then save it as a MIDI file, learn it, or export it to video.

use crate::song::{save_midi, Song, SongEvent};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Default)]
pub struct ClipBuffer {
    ev: VecDeque<(Instant, [u8; 3], u8)>,
}

impl ClipBuffer {
    pub fn push(&mut self, t: Instant, b: [u8; 3], len: u8, keep_secs: f64) {
        let st = b[0] & 0xF0;
        // channel messages only (notes, pedal and other controllers, program, bend)
        if !(0x80..=0xE0).contains(&st) {
            return;
        }
        self.ev.push_back((t, b, len));
        while let Some(f) = self.ev.front() {
            if t.saturating_duration_since(f.0).as_secs_f64() > keep_secs {
                self.ev.pop_front();
            } else {
                break;
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        !self.ev.iter().any(|e| e.1[0] & 0xF0 == 0x90 && e.1[2] > 0)
    }

    /// Freeze what's in the buffer (you can keep playing while you trim).
    pub fn snapshot(&self, now: Instant) -> Option<Clip> {
        let first = self.ev.front()?.0;
        let events: Vec<(f64, [u8; 3], u8)> =
            self.ev.iter().map(|e| (e.0.saturating_duration_since(first).as_secs_f64(), e.1, e.2)).collect();
        let length = now.saturating_duration_since(first).as_secs_f64().max(events.last().map_or(0.0, |e| e.0));
        let mut notes = Vec::new();
        let mut open: Vec<Option<(f64, u8)>> = vec![None; 128];
        for &(t, b, _) in &events {
            let (st, p, v) = (b[0] & 0xF0, (b[1] & 0x7F) as usize, b[2]);
            if st == 0x90 && v > 0 {
                if let Some((s, vv)) = open[p].take() {
                    notes.push((s, t, p as u8, vv));
                }
                open[p] = Some((t, v));
            } else if st == 0x80 || st == 0x90 {
                if let Some((s, vv)) = open[p].take() {
                    notes.push((s, t, p as u8, vv));
                }
            }
        }
        for (p, o) in open.iter().enumerate() {
            if let Some((s, v)) = o {
                notes.push((*s, length, p as u8, *v));
            }
        }
        notes.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        let first_note = notes.first().map_or(0.0, |n| n.0);
        let last_note = notes.iter().map(|n| n.1).fold(0.0, f64::max);
        let sel = ((first_note - 0.25).max(0.0), (last_note + 0.5).min(length.max(0.1)));
        Some(Clip { events, length, notes: std::sync::Arc::new(notes), sel })
    }
}

pub struct Clip {
    /// seconds from the start of the buffer
    pub events: Vec<(f64, [u8; 3], u8)>,
    pub length: f64,
    /// (start, end, pitch, velocity), for drawing the timeline
    pub notes: std::sync::Arc<Vec<(f64, f64, u8, u8)>>,
    /// the part to keep
    pub sel: (f64, f64),
}

impl Clip {
    /// The selected part, starting at 0: pedal/controller state at the start is carried in,
    /// notes held past the end are released there.
    pub fn trimmed(&self) -> Vec<(f64, [u8; 3], u8)> {
        let (a, b) = self.sel;
        let mut out = Vec::new();
        let mut ctl: std::collections::BTreeMap<(u8, u8), ([u8; 3], u8)> = Default::default();
        let mut on = [false; 16 * 128];
        for &(t, ev, len) in &self.events {
            let st = ev[0] & 0xF0;
            if t < a {
                if st == 0xB0 || st == 0xC0 || st == 0xE0 {
                    ctl.insert((ev[0], if st == 0xB0 { ev[1] } else { 0 }), (ev, len));
                }
                continue;
            }
            if t > b {
                break;
            }
            let idx = (ev[0] & 0x0F) as usize * 128 + (ev[1] & 0x7F) as usize;
            match st {
                0x90 if ev[2] > 0 => on[idx] = true,
                0x80 | 0x90 => {
                    if !on[idx] {
                        continue; // its note-on is before the clip
                    }
                    on[idx] = false;
                }
                _ => {}
            }
            out.push((t - a, ev, len));
        }
        let mut lead: Vec<(f64, [u8; 3], u8)> = ctl.into_values().map(|(e, l)| (0.0, e, l)).collect();
        for (idx, held) in on.iter().enumerate() {
            if *held {
                out.push((b - a, [0x80 | (idx / 128) as u8, (idx % 128) as u8, 0], 3));
            }
        }
        lead.extend(out);
        lead
    }

    pub fn to_song(&self) -> Song {
        let ev: Vec<SongEvent> = self.trimmed().iter().map(|&(t, bytes, _)| SongEvent { t, bytes, track: 0 }).collect();
        Song::from_events("clip.mid".into(), ev, self.sel.1 - self.sel.0)
    }

    pub fn save(&self, folder: &Path) -> Result<PathBuf, String> {
        std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
        let mut n = 1;
        let mut path = folder.join("clip 1.mid");
        while path.exists() {
            n += 1;
            path = folder.join(format!("clip {n}.mid"));
        }
        save_midi(&path, &self.trimmed())?;
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn trim_keeps_pedal_and_closes_notes() {
        let t0 = Instant::now();
        let at = |s: f64| t0 + Duration::from_secs_f64(s);
        let mut b = ClipBuffer::default();
        b.push(at(0.0), [0xB0, 64, 127], 3, 300.0); // pedal down
        b.push(at(1.0), [0x90, 60, 90], 3, 300.0);
        b.push(at(2.0), [0x80, 60, 0], 3, 300.0);
        b.push(at(3.0), [0x90, 64, 90], 3, 300.0);
        b.push(at(5.0), [0x80, 64, 0], 3, 300.0);
        let mut c = b.snapshot(at(6.0)).unwrap();
        c.sel = (1.5, 4.0);
        let tr = c.trimmed();
        assert_eq!(tr[0], (0.0, [0xB0, 64, 127], 3), "pedal carried in");
        assert!(!tr.iter().any(|e| e.1[1] == 60), "C's note-off without its note-on is dropped");
        assert_eq!(tr.last().unwrap().1, [0x80, 64, 0], "E released at the end");
        assert!((tr.last().unwrap().0 - 2.5).abs() < 1e-9);
        assert_eq!(c.to_song().notes.len(), 1);
    }

    #[test]
    fn buffer_forgets_old_events() {
        let t0 = Instant::now();
        let mut b = ClipBuffer::default();
        b.push(t0, [0x90, 60, 90], 3, 10.0);
        b.push(t0 + Duration::from_secs(20), [0x90, 62, 90], 3, 10.0);
        assert_eq!(b.ev.len(), 1);
    }
}
