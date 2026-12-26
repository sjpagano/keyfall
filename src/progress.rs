//! What you know so far: every fact of every key ("the 6th of D major"), how fast you answered it,
//! and when to ask again. Kept in progress.json, apart from the settings.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// From this level on, an answer counts as known by heart.
pub const SOLID: u8 = 3;
const TOP: u8 = 6;
/// How long to wait before asking again, for each level.
const WAIT: [u64; TOP as usize + 1] = [15, 60, 600, 20 * 3600, 3 * 86_400, 7 * 86_400, 21 * 86_400];
const HOUR: u64 = 3600;

/// One thing to know, and how well you know it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Skill {
    /// 0 just missed ... 3 known by heart ... 6 known for weeks
    pub level: u8,
    /// how long answers take, in seconds (the latest count most)
    pub secs: f32,
    pub seen: u32,
    pub missed: u32,
    /// when it was asked last (unix seconds)
    pub last: u64,
}

impl Skill {
    pub fn solid(&self) -> bool {
        self.level >= SOLID
    }

    pub fn due(&self) -> u64 {
        self.last + WAIT[self.level.min(TOP) as usize]
    }

    /// Learn from an answer. Slow answers don't count as known.
    pub fn answer(&mut self, right: bool, secs: f32, target: f32, now: u64) {
        let fast = right && secs <= target;
        if !right {
            self.level = 0;
            self.missed += 1;
        } else if !fast {
            // right, but it took thinking: ask again soon
            self.level = if self.level >= SOLID { SOLID - 1 } else { self.level.max(1) };
        } else if self.seen == 0 {
            // known already
            self.level = SOLID;
        } else if self.level < SOLID || now >= self.due() {
            // once it's solid, only an answer after the wait proves more
            self.level = (self.level + 1).min(TOP);
        }
        if right {
            self.secs = if self.secs > 0.0 { self.secs * 0.5 + secs * 0.5 } else { secs };
        }
        self.seen += 1;
        self.last = now;
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Progress {
    pub skills: BTreeMap<String, Skill>,
    /// days in a row with a finished daily session
    pub streak: u32,
    /// when the last daily session was finished (unix seconds)
    pub last_daily: u64,
    #[serde(skip)]
    path: PathBuf,
    #[serde(skip)]
    dirty: bool,
    /// counts changes
    #[serde(skip)]
    pub rev: u32,
}

pub fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl Progress {
    pub fn load(path: &Path) -> Self {
        let mut p: Progress = match std::fs::read_to_string(path) {
            Ok(text) => match serde_json::from_str(&text) {
                Ok(p) => p,
                Err(e) => {
                    // keep the file that can't be read instead of writing over it
                    crate::log!("Could not read {}: {e}", path.display());
                    let _ = std::fs::rename(path, path.with_extension("json.bad"));
                    Progress::default()
                }
            },
            Err(_) => Progress::default(),
        };
        p.path = path.to_path_buf();
        p
    }

    /// Write what's new. The old file stays whole until the new one is complete.
    pub fn save(&mut self) {
        if !self.dirty || self.path.as_os_str().is_empty() {
            return;
        }
        self.dirty = false;
        let tmp = self.path.with_extension("json.tmp");
        let done = serde_json::to_string(self).map_err(|e| e.to_string()).and_then(|t| std::fs::write(&tmp, t).map_err(|e| e.to_string())).and_then(|_| std::fs::rename(&tmp, &self.path).map_err(|e| e.to_string()));
        if let Err(e) = done {
            crate::log!("Could not save progress: {e}");
        }
    }

    pub fn get(&self, id: &str) -> Skill {
        self.skills.get(id).copied().unwrap_or_default()
    }

    pub fn answer(&mut self, id: &str, right: bool, secs: f32, target: f32, now: u64) {
        self.skills.entry(id.to_string()).or_default().answer(right, secs, target, now);
        self.dirty = true;
        self.rev += 1;
    }

    /// A daily session was finished; days are counted by the hours between sessions, so a late
    /// night and the next morning don't break or double a streak.
    pub fn finish_daily(&mut self, now: u64) {
        let gap = now.saturating_sub(self.last_daily);
        if self.last_daily > 0 && gap < 12 * HOUR {
            return; // twice in a day
        }
        self.streak = if self.last_daily > 0 && gap < 42 * HOUR { self.streak + 1 } else { 1 };
        self.last_daily = now;
        self.dirty = true;
        self.rev += 1;
    }

    /// The streak as of now (0 once a day was skipped).
    pub fn streak_now(&self, now: u64) -> u32 {
        if now.saturating_sub(self.last_daily) < 42 * HOUR { self.streak } else { 0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels() {
        let mut s = Skill::default();
        s.answer(true, 1.0, 2.0, 100);
        assert!(s.solid(), "fast the first time means it's known already");
        s.answer(true, 1.0, 2.0, 200);
        assert_eq!(s.level, SOLID, "asking again too soon proves nothing");
        s.answer(true, 1.0, 2.0, 200 + 21 * HOUR);
        assert_eq!(s.level, SOLID + 1);
        s.answer(true, 5.0, 2.0, 300 + 21 * HOUR);
        assert!(!s.solid(), "slow isn't known by heart");
        s.answer(false, 1.0, 2.0, 400 + 21 * HOUR);
        assert_eq!((s.level, s.missed), (0, 1));
        for i in 0..3 {
            s.answer(true, 1.0, 2.0, 500 + 21 * HOUR + i);
        }
        assert!(s.solid());
    }

    #[test]
    fn streaks() {
        let mut p = Progress::default();
        let t = 1_000_000;
        p.finish_daily(t);
        p.finish_daily(t + HOUR);
        assert_eq!(p.streak, 1);
        p.finish_daily(t + 24 * HOUR);
        assert_eq!(p.streak, 2);
        assert_eq!(p.streak_now(t + 30 * HOUR), 2);
        assert_eq!(p.streak_now(t + 80 * HOUR), 0);
        p.finish_daily(t + 80 * HOUR);
        assert_eq!(p.streak, 1);
    }

    #[test]
    fn saves_and_loads() {
        let f = std::env::temp_dir().join(format!("kf-progress-{}.json", std::process::id()));
        let mut p = Progress::load(&f);
        p.answer("2M-deg6", true, 1.5, 2.0, 77);
        p.save();
        let q = Progress::load(&f);
        assert_eq!(q.skills, p.skills);
        std::fs::write(&f, "{broken").unwrap();
        assert!(Progress::load(&f).skills.is_empty());
        assert!(f.with_extension("json.bad").exists());
        let _ = std::fs::remove_file(f.with_extension("json.bad"));
    }
}
