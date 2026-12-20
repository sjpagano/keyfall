//! Fetch a tutorial video from a link (YouTube and the many other sites yt-dlp knows). yt-dlp and
//! the Deno JavaScript runtime it needs for YouTube are downloaded next to the app the first time,
//! from their GitHub releases; ffmpeg joins the picture and the sound into one MP4.

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

pub enum Msg {
    Status(String),
    Progress(f32),
    Done(Result<PathBuf, String>),
}

pub struct Fetch {
    rx: Receiver<Msg>,
    child: Arc<Mutex<Option<Child>>>,
    pub url: String,
    pub status: String,
    pub progress: Option<f32>,
}

impl Fetch {
    /// Status updates since the last call; returns the result once, when it's done.
    pub fn poll(&mut self) -> Option<Result<PathBuf, String>> {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Status(s) => self.status = s,
                Msg::Progress(p) => self.progress = Some(p),
                Msg::Done(r) => return Some(r),
            }
        }
        None
    }

    pub fn cancel(&mut self) {
        if let Ok(mut c) = self.child.lock() {
            if let Some(ch) = c.as_mut() {
                let _ = ch.kill();
            }
        }
    }
}

impl Drop for Fetch {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// Looks like a web link.
pub fn is_link(s: &str) -> bool {
    let s = s.trim();
    (s.starts_with("https://") || s.starts_with("http://")) && !s.contains(char::is_whitespace) && s.len() > 10
}

fn cmd(p: &Path) -> Command {
    let mut c = Command::new(p);
    crate::export::no_window(&mut c);
    c
}

fn works(p: &Path, arg: &str) -> bool {
    cmd(p).arg(arg).stdout(Stdio::null()).stderr(Stdio::null()).status().map(|s| s.success()).unwrap_or(false)
}

fn curl_to(url: &str, dest: &Path) -> Result<(), String> {
    let tmp = dest.with_extension("part");
    let mut c = Command::new("curl");
    c.args(["-L", "--fail", "-s", "--max-time", "600", "-o"]).arg(&tmp).arg(url);
    crate::export::no_window(&mut c);
    if !c.status().map(|s| s.success()).unwrap_or(false) {
        let _ = std::fs::remove_file(&tmp);
        return Err("download failed (no internet, or blocked)".into());
    }
    std::fs::rename(&tmp, dest).map_err(|e| e.to_string())
}

#[cfg(unix)]
fn make_executable(p: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755));
}
#[cfg(not(unix))]
fn make_executable(_p: &Path) {}

/// yt-dlp: next to the app (fetched the first time, refreshed weekly) or on PATH.
fn ytdlp(tools: &Path, say: &Sender<Msg>) -> Result<PathBuf, String> {
    let (exe, asset) = if cfg!(windows) { ("yt-dlp.exe", "yt-dlp.exe") } else { ("yt-dlp", "yt-dlp_linux") };
    let local = tools.join(exe);
    if local.is_file() {
        // sites change often and old copies stop working: update now and then
        let old = std::fs::metadata(&local).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|e| e.as_secs() > 7 * 86400);
        if old {
            let _ = say.send(Msg::Status("Updating yt-dlp...".into()));
            let _ = cmd(&local).arg("-U").stdout(Stdio::null()).stderr(Stdio::null()).status();
            if let Ok(f) = std::fs::File::options().append(true).open(&local) {
                let _ = f.set_modified(std::time::SystemTime::now());
            }
        }
        return Ok(local);
    }
    if works(Path::new(exe), "--version") {
        return Ok(PathBuf::from(exe));
    }
    let _ = say.send(Msg::Status("Getting yt-dlp (once)...".into()));
    std::fs::create_dir_all(tools).map_err(|e| e.to_string())?;
    curl_to(&format!("https://github.com/yt-dlp/yt-dlp/releases/latest/download/{asset}"), &local)?;
    make_executable(&local);
    Ok(local)
}

/// Deno, which yt-dlp uses to read YouTube's pages: next to the app or on PATH.
fn deno(tools: &Path, say: &Sender<Msg>) -> Result<PathBuf, String> {
    let exe = if cfg!(windows) { "deno.exe" } else { "deno" };
    let local = tools.join(exe);
    if local.is_file() {
        return Ok(local);
    }
    if works(Path::new(exe), "--version") {
        return Ok(PathBuf::from(exe));
    }
    let _ = say.send(Msg::Status("Getting Deno for yt-dlp (once)...".into()));
    let asset = if cfg!(windows) { "deno-x86_64-pc-windows-msvc.zip" } else { "deno-x86_64-unknown-linux-gnu.zip" };
    let zip_path = tools.join("deno-download.zip");
    curl_to(&format!("https://github.com/denoland/deno/releases/latest/download/{asset}"), &zip_path)?;
    let r = (|| -> Result<(), String> {
        let f = std::fs::File::open(&zip_path).map_err(|e| e.to_string())?;
        let mut z = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;
        let mut entry = z.by_name(exe).map_err(|_| "deno not found in the download".to_string())?;
        let mut data = Vec::new();
        entry.read_to_end(&mut data).map_err(|e| e.to_string())?;
        std::fs::write(&local, data).map_err(|e| e.to_string())
    })();
    let _ = std::fs::remove_file(&zip_path);
    r?;
    make_executable(&local);
    Ok(local)
}

/// yt-dlp's error without its boilerplate: "[youtube] id: Video unavailable; please report..."
/// -> "Video unavailable".
fn short_error(line: &str) -> String {
    let mut e = line.trim_start_matches("ERROR:").trim();
    if e.starts_with('[') {
        if let Some(i) = e.find(": ") {
            e = &e[i + 2..];
        }
    }
    let e = e.split("; please report").next().unwrap_or(e);
    let e = e.split(" (caused by").next().unwrap_or(e).trim();
    if e.chars().count() > 160 {
        format!("{}...", e.chars().take(160).collect::<String>())
    } else {
        e.to_string()
    }
}

/// "[download]  42.3% of ..." -> 0.423
fn parse_progress(line: &str) -> Option<f32> {
    let rest = line.trim().strip_prefix("[download]")?.trim_start();
    let pct = rest.split('%').next()?.trim();
    pct.parse::<f32>().ok().map(|p| (p / 100.0).clamp(0.0, 1.0))
}

/// Download the video at `url` into `folder`.
pub fn start(base_dir: PathBuf, ffmpeg: PathBuf, url: String, folder: PathBuf) -> Fetch {
    let (tx, rx) = channel();
    let child: Arc<Mutex<Option<Child>>> = Arc::new(Mutex::new(None));
    let ch = child.clone();
    let u = url.clone();
    std::thread::spawn(move || {
        let r = run(&base_dir, &ffmpeg, &u, &folder, &tx, &ch);
        let _ = tx.send(Msg::Done(r));
    });
    Fetch { rx, child, url, status: "Starting...".into(), progress: None }
}

fn run(base_dir: &Path, ffmpeg: &Path, url: &str, folder: &Path, say: &Sender<Msg>, child: &Arc<Mutex<Option<Child>>>) -> Result<PathBuf, String> {
    let tools = base_dir.join("tools");
    let yt = ytdlp(&tools, say)?;
    let dn = deno(&tools, say).ok();
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let _ = say.send(Msg::Status("Downloading the video...".into()));
    let mut c = cmd(&yt);
    c.args(["--no-playlist", "--newline", "--progress", "--no-mtime"]);
    if let Some(d) = &dn {
        c.arg("--js-runtimes").arg(format!("deno:{}", d.display()));
    }
    // H.264 up to 1080p decodes fastest; anything else if that isn't offered
    c.args(["-f", "bv*[height<=1080][vcodec^=avc1]+ba[ext=m4a]/bv*[height<=1080]+ba/b[height<=1080]/b", "--merge-output-format", "mp4"]);
    c.arg("--ffmpeg-location").arg(ffmpeg);
    c.arg("-o").arg(folder.join("%(title).80B [%(id)s].%(ext)s"));
    c.args(["--print", "after_move:filepath", "--"]).arg(url);
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut proc = c.spawn().map_err(|e| format!("couldn't run yt-dlp: {e}"))?;
    let out = proc.stdout.take();
    let err = proc.stderr.take();
    *child.lock().unwrap() = Some(proc);
    // progress can come on either stream
    let s2 = say.clone();
    let err_thread = std::thread::spawn(move || {
        let mut last_err = String::new();
        if let Some(e) = err {
            for line in BufReader::new(e).lines().map_while(Result::ok) {
                if let Some(p) = parse_progress(&line) {
                    let _ = s2.send(Msg::Progress(p));
                } else if line.starts_with("ERROR") {
                    last_err = short_error(&line);
                }
            }
        }
        last_err
    });
    let mut path = None;
    if let Some(o) = out {
        for line in BufReader::new(o).lines().map_while(Result::ok) {
            if let Some(p) = parse_progress(&line) {
                let _ = say.send(Msg::Progress(p));
            } else if !line.trim().is_empty() && !line.starts_with('[') {
                path = Some(PathBuf::from(line.trim()));
            }
        }
    }
    let last_err = err_thread.join().unwrap_or_default();
    let status = child.lock().unwrap().take().map(|mut c| c.wait());
    match (path, status) {
        (Some(p), Some(Ok(st))) if st.success() && p.is_file() => Ok(p),
        _ if !last_err.is_empty() => Err(last_err),
        _ => Err("the download didn't finish".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_lines() {
        assert_eq!(parse_progress("[download]  42.5% of   12.34MiB at    2.10MiB/s ETA 00:05"), Some(0.425));
        assert_eq!(parse_progress("[download] 100% of 1.00MiB"), Some(1.0));
        assert_eq!(parse_progress("[download] Destination: x.mp4"), None);
        assert_eq!(parse_progress("[youtube] abc: Downloading webpage"), None);
    }

    #[test]
    fn errors() {
        assert_eq!(short_error("ERROR: [youtube] abc: Video unavailable. This video is private; please report this issue on ..."), "Video unavailable. This video is private");
    }

    #[test]
    fn links() {
        assert!(is_link("https://www.youtube.com/watch?v=abcdefghijk"));
        assert!(is_link(" https://youtu.be/abcdefghijk "));
        assert!(!is_link("C:\\videos\\x.mp4"));
        assert!(!is_link("https://a b"));
    }
}

#[cfg(test)]
mod live {
    /// PV_FETCH=<link> cargo test fetch_a_link -- --ignored --nocapture (downloads yt-dlp and Deno)
    #[test]
    #[ignore]
    fn fetch_a_link() {
        let Ok(url) = std::env::var("PV_FETCH") else { return };
        let dir = std::env::temp_dir().join("keyfall-fetch-test");
        let mut f = super::start(dir.clone(), "ffmpeg".into(), url, dir.join("tutorials"));
        let t0 = std::time::Instant::now();
        loop {
            if let Some(r) = f.poll() {
                println!("result: {r:?}");
                break;
            }
            if t0.elapsed().as_secs() > 300 {
                panic!("timed out: {}", f.status);
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        println!("last status: {}", f.status);
        for e in std::fs::read_dir(dir.join("tools")).unwrap().flatten() {
            println!("tool: {}", e.path().display());
        }
    }
}
