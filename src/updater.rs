//! Updates from the app's GitHub releases, and the one-time piano-sound download.
//!
//! An update downloads the newest release's Windows zip, unpacks it next to the app, swaps the
//! program file (Windows allows renaming a running .exe, so the old one becomes `.old` and is
//! deleted on the next start) and restarts. config.toml, your presets, recordings, clips and
//! videos are never touched; built-in presets refresh themselves on start.

use crate::appinfo;
use crate::export::no_window;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct Release {
    pub version: String,
    pub notes: String,
    pub zip_url: String,
    pub size: u64,
}

/// "1.2.10" > "1.2.9"; a leading "v" is ignored.
pub fn newer(a: &str, b: &str) -> bool {
    let p = |s: &str| -> Vec<u64> { s.trim().trim_start_matches(['v', 'V']).split(['.', '-']).map(|x| x.parse().unwrap_or(0)).collect() };
    let (a, b) = (p(a), p(b));
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
        if x != y {
            return x > y;
        }
    }
    false
}

fn curl() -> Command {
    let mut c = Command::new("curl");
    no_window(&mut c);
    c
}

/// Ask GitHub for the newest release. Ok(None) = already up to date.
pub fn check() -> Receiver<Result<Option<Release>, String>> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let r = (|| {
            let url = format!("https://api.github.com/repos/{}/{}/releases/latest", appinfo::REPO_OWNER, appinfo::REPO_NAME);
            let j = api_get(&url)?;
            let version = j["tag_name"].as_str().unwrap_or_default().trim_start_matches(['v', 'V']).to_string();
            if version.is_empty() || !newer(&version, appinfo::VERSION) {
                return Ok(None);
            }
            let asset = j["assets"]
                .as_array()
                .and_then(|a| a.iter().find(|x| x["name"].as_str().is_some_and(|n| n.to_lowercase().ends_with("-windows.zip"))))
                .ok_or("the new version has no Windows download yet")?;
            Ok(Some(Release {
                version,
                notes: j["body"].as_str().unwrap_or_default().to_string(),
                zip_url: asset["browser_download_url"].as_str().unwrap_or_default().to_string(),
                size: asset["size"].as_u64().unwrap_or(0),
            }))
        })();
        let _ = tx.send(r);
    });
    rx
}

/// A file being downloaded on a background thread.
pub struct Download {
    pub done: Receiver<Result<PathBuf, String>>,
    pub bytes: Arc<AtomicU64>,
    pub total: Arc<AtomicU64>,
}

impl Download {
    pub fn fraction(&self) -> f32 {
        let total = self.total.load(Ordering::Relaxed);
        if total == 0 {
            return 0.0;
        }
        (self.bytes.load(Ordering::Relaxed) as f64 / total as f64).clamp(0.0, 1.0) as f32
    }
}

pub fn download(url: String, dest: PathBuf, total: u64) -> Download {
    start(dest, total, move || Ok(url))
}

/// The piano sound: the first .sf2 file on the repo's "piano-sound" release.
pub fn download_sound(dest: PathBuf) -> Download {
    let total = Arc::new(AtomicU64::new(0));
    let t2 = total.clone();
    let mut d = start(dest, 0, move || {
        let url = format!("https://api.github.com/repos/{}/{}/releases/tags/{}", appinfo::REPO_OWNER, appinfo::REPO_NAME, appinfo::SOUND_TAG);
        let j = api_get(&url)?;
        let asset = j["assets"]
            .as_array()
            .and_then(|a| a.iter().find(|x| x["name"].as_str().is_some_and(|n| n.to_lowercase().ends_with(".sf2"))))
            .ok_or("the piano sound isn't available yet")?;
        t2.store(asset["size"].as_u64().unwrap_or(0), Ordering::Relaxed);
        Ok(asset["browser_download_url"].as_str().unwrap_or_default().to_string())
    });
    d.total = total;
    d
}

fn api_get(url: &str) -> Result<serde_json::Value, String> {
    let out = curl()
        .args(["-sL", "--fail", "--max-time", "20", "-H", "Accept: application/vnd.github+json", "-H"])
        .arg(format!("User-Agent: {}-updater", appinfo::NAME))
        .arg(url)
        .output()
        .map_err(|e| format!("couldn't run curl: {e}"))?;
    if !out.status.success() {
        return Err("couldn't reach GitHub".to_string());
    }
    serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())
}

fn start(dest: PathBuf, total: u64, url: impl FnOnce() -> Result<String, String> + Send + 'static) -> Download {
    let (tx, rx) = channel();
    let bytes = Arc::new(AtomicU64::new(0));
    let b2 = bytes.clone();
    std::thread::spawn(move || {
        let r = (|| {
            let url = url()?;
            if let Some(d) = dest.parent() {
                std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
            }
            let part = dest.with_extension("part");
            let mut child = curl()
                .args(["-L", "--fail", "-s", "-o"])
                .arg(&part)
                .arg(&url)
                .spawn()
                .map_err(|e| format!("couldn't run curl: {e}"))?;
            let status = loop {
                if let Some(st) = child.try_wait().map_err(|e| e.to_string())? {
                    break st;
                }
                if let Ok(m) = std::fs::metadata(&part) {
                    b2.store(m.len(), Ordering::Relaxed);
                }
                std::thread::sleep(std::time::Duration::from_millis(150));
            };
            if !status.success() {
                let _ = std::fs::remove_file(&part);
                return Err("download failed (check your internet connection)".to_string());
            }
            let _ = std::fs::remove_file(&dest);
            std::fs::rename(&part, &dest).map_err(|e| e.to_string())?;
            Ok(dest)
        })();
        let _ = tx.send(r);
    });
    Download { done: rx, bytes, total: Arc::new(AtomicU64::new(total)) }
}

fn walk_exe(dir: &Path, depth: u32) -> Option<PathBuf> {
    let rd = std::fs::read_dir(dir).ok()?;
    let mut dirs = Vec::new();
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            dirs.push(p);
        } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("exe"))
            && !p.file_stem().is_some_and(|s| s.to_string_lossy().to_lowercase().starts_with("ffmpeg"))
        {
            return Some(p);
        }
    }
    if depth == 0 {
        return None;
    }
    dirs.into_iter().find_map(|d| walk_exe(&d, depth - 1))
}

/// Unpack a downloaded update zip and swap the program in place. Returns the new program's path.
pub fn install(zip: &Path) -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = exe.parent().ok_or("no app folder")?.to_path_buf();
    let tmp = dir.join("update-tmp");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let mut c = Command::new("tar");
    c.arg("-xf").arg(zip).arg("-C").arg(&tmp);
    no_window(&mut c);
    if !c.status().map(|s| s.success()).unwrap_or(false) {
        return Err("couldn't unpack the update".into());
    }
    let new_exe = walk_exe(&tmp, 2).ok_or("the update has no program in it")?;
    let new_dir = new_exe.parent().unwrap_or(&tmp).to_path_buf();
    let target = dir.join(new_exe.file_name().ok_or("bad file name")?);
    // move the running program out of the way, then put the new one in its place
    let old = exe.with_extension("old");
    let _ = std::fs::remove_file(&old);
    std::fs::rename(&exe, &old).map_err(|e| format!("couldn't replace the program: {e}"))?;
    if let Err(e) = std::fs::copy(&new_exe, &target) {
        let _ = std::fs::rename(&old, &exe);
        return Err(format!("couldn't copy the new program: {e}"));
    }
    for f in ["README.md", "CREDITS.md", "LICENSE.txt", "LICENSE"] {
        let src = new_dir.join(f);
        if src.is_file() {
            let _ = std::fs::copy(&src, dir.join(f));
        }
    }
    let _ = std::fs::remove_dir_all(&tmp);
    let _ = std::fs::remove_file(zip);
    Ok(target)
}

/// Remove what an earlier update left behind.
pub fn cleanup() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::fs::remove_file(exe.with_extension("old"));
        if let Some(dir) = exe.parent() {
            let _ = std::fs::remove_dir_all(dir.join("update-tmp"));
            if let Ok(rd) = std::fs::read_dir(dir) {
                for e in rd.flatten() {
                    let p = e.path();
                    if p.extension().is_some_and(|x| x == "old") {
                        let _ = std::fs::remove_file(p);
                    }
                }
            }
        }
    }
}

/// Start the (new) program and let this one exit.
pub fn relaunch(exe: &Path) -> bool {
    let mut c = Command::new(exe);
    if let Some(d) = exe.parent() {
        c.current_dir(d);
    }
    c.spawn().is_ok()
}

#[cfg(test)]
mod tests {
    use super::newer;
    #[test]
    fn versions() {
        assert!(newer("1.0.1", "1.0.0"));
        assert!(newer("v1.10.0", "1.9.9"));
        assert!(!newer("1.0.0", "1.0.0"));
        assert!(!newer("0.9", "1.0.0"));
    }
}
