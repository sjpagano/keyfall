//! Tiny logger: writes to piano-viz.log next to the config, keeps recent lines for the in-app log view,
//! and mirrors to stderr (visible when run from a terminal).

use std::collections::VecDeque;
use std::io::Write;
use std::sync::Mutex;

static LOG: Mutex<Option<std::fs::File>> = Mutex::new(None);
static RECENT: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());

pub fn init(path: &std::path::Path) {
    if let Ok(f) = std::fs::File::create(path) {
        *LOG.lock().unwrap() = Some(f);
    }
}

pub fn write(msg: String) {
    eprintln!("{msg}");
    if let Ok(mut g) = LOG.lock() {
        if let Some(f) = g.as_mut() {
            let _ = writeln!(f, "{msg}");
        }
    }
    if let Ok(mut r) = RECENT.lock() {
        r.push_back(msg);
        while r.len() > 200 {
            r.pop_front();
        }
    }
}

pub fn recent() -> Vec<String> {
    RECENT.lock().map(|r| r.iter().cloned().collect()).unwrap_or_default()
}

#[macro_export]
macro_rules! log {
    ($($t:tt)*) => { $crate::log::write(format!($($t)*)) };
}
