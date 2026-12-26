//! One piano key (A0 unless changed) that pauses and rewinds the song or tutorial video, so your hands
//! never leave the keyboard. The MIDI threads catch it before the sound engine, so it makes no
//! sound, isn't recorded or scored, and isn't sent to friends. It is an ordinary key again as
//! soon as the song or video closes or the option is turned off.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Two presses closer together than this count as a double press.
const QUICK: Duration = Duration::from_millis(450);
/// How far back a double press goes (s).
pub const BACK: f64 = 5.0;
const OFF: u8 = 255;

/// Catches the key's messages on their way in from a MIDI keyboard.
pub struct Catcher {
    key: AtomicU8,
    /// which keys were caught going down, so their release is caught too
    down: [AtomicBool; 128],
    presses: Mutex<Vec<Instant>>,
}

pub static CATCHER: Catcher = Catcher::new();

impl Catcher {
    const fn new() -> Self {
        Self { key: AtomicU8::new(OFF), down: [const { AtomicBool::new(false) }; 128], presses: Mutex::new(Vec::new()) }
    }

    /// The key to catch from now on (None = every key plays).
    pub fn watch(&self, key: Option<u8>) {
        self.key.store(key.unwrap_or(OFF), Ordering::Relaxed);
    }

    /// A message from the keyboard, pressed at `t`. True = it was the control key: don't play it.
    pub fn catch(&self, b: [u8; 3], t: Instant) -> bool {
        let st = b[0] & 0xF0;
        if !matches!(st, 0x80 | 0x90 | 0xA0) {
            return false;
        }
        let p = b[1] & 0x7F;
        let down = &self.down[p as usize];
        if st == 0x90 && b[2] > 0 {
            let ours = p == self.key.load(Ordering::Relaxed);
            down.store(ours, Ordering::Relaxed);
            if ours {
                if let Ok(mut q) = self.presses.lock() {
                    q.push(t);
                }
            }
            return ours;
        }
        if st == 0xA0 {
            return down.load(Ordering::Relaxed); // pressure while it's held
        }
        // a key that was already sounding when it became the control key still gets its release
        down.swap(false, Ordering::Relaxed)
    }

    /// The presses since the last call.
    pub fn take(&self) -> Vec<Instant> {
        self.presses.lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    PlayPause,
    /// go to `to`, and play or stay paused as before the first press
    Rewind { to: f64, play: bool },
}

/// The key for a song: the chosen one, or the highest key on screen when the song itself plays that
/// one (you couldn't play the song otherwise). None when it plays both.
pub fn for_song(chosen: u8, highest: u8, plays: impl Fn(u8) -> bool) -> Option<u8> {
    [chosen, highest].into_iter().find(|k| !plays(*k))
}

/// Turns presses into actions. The first press acts at once, so pausing never lags; a quick second
/// one goes back from where the first landed and undoes its play or pause. More quick presses go
/// back further.
#[derive(Default)]
pub struct Taps {
    /// the last press, where the song or video was at the first one, whether it played, quick presses since
    run: Option<(Instant, f64, bool, u32)>,
}

impl Taps {
    /// A press at `t`, with the song or video at `pos` and starting at `first` (a song has a lead-in).
    pub fn press(&mut self, t: Instant, pos: f64, first: f64, playing: bool) -> Act {
        match &mut self.run {
            Some((last, from, play, n)) if t.saturating_duration_since(*last) < QUICK => {
                *last = t;
                *n += 1;
                Act::Rewind { to: (*from - BACK * *n as f64).max(first), play: *play }
            }
            _ => {
                self.run = Some((t, pos, playing, 0));
                Act::PlayPause
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn only_the_chosen_key_is_caught() {
        let c = Catcher::new();
        let t = Instant::now();
        assert!(!c.catch([0x90, 21, 80], t), "off: it plays");
        c.watch(Some(21));
        assert!(!c.catch([0x80, 21, 0], t), "a note that was sounding is released");
        assert!(c.catch([0x90, 21, 80], t));
        assert!(!c.catch([0x90, 22, 80], t));
        assert!(!c.catch([0xB0, 21, 80], t), "controller 21 isn't a key");
        c.watch(None);
        assert!(c.catch([0x90, 21, 0], t), "released after it was turned off: still ours");
        assert!(!c.catch([0x90, 21, 80], t));
        assert_eq!(c.take().len(), 1);
        assert!(c.take().is_empty());
    }

    #[test]
    fn one_press_pauses_two_go_back() {
        let (mut k, t) = (Taps::default(), Instant::now());
        assert_eq!(k.press(t, 20.0, 0.0, true), Act::PlayPause);
        assert_eq!(k.press(t + ms(250), 20.0, 0.0, false), Act::Rewind { to: 15.0, play: true });
        assert_eq!(k.press(t + ms(500), 15.2, 0.0, true), Act::Rewind { to: 10.0, play: true });
        // slowly: pause, then play
        assert_eq!(k.press(t + ms(2000), 11.0, 0.0, true), Act::PlayPause);
        assert_eq!(k.press(t + ms(3000), 11.0, 0.0, false), Act::PlayPause);
        // paused stays paused, and never before the start
        assert_eq!(k.press(t + ms(9000), 3.0, 0.0, false), Act::PlayPause);
        assert_eq!(k.press(t + ms(9200), 3.2, 0.0, true), Act::Rewind { to: 0.0, play: false });
    }

    #[test]
    fn a_song_that_plays_the_key_gets_another() {
        assert_eq!(for_song(21, 108, |_| false), Some(21));
        assert_eq!(for_song(21, 108, |k| k == 21), Some(108));
        assert_eq!(for_song(21, 108, |k| k == 21 || k == 108), None);
    }

    #[test]
    fn a_song_goes_back_into_its_lead_in() {
        let (mut k, t) = (Taps::default(), Instant::now());
        assert_eq!(k.press(t, 1.0, -2.0, true), Act::PlayPause);
        assert_eq!(k.press(t + ms(200), 1.0, -2.0, false), Act::Rewind { to: -2.0, play: true });
    }
}
