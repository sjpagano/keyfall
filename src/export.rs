//! Export a MIDI file to an MP4 video: the song is rendered off screen frame by frame at a fixed
//! frame rate (so the video is perfectly smooth however fast the PC is), the sound is rendered
//! off line with the same piano and effects, and ffmpeg encodes both.

use crate::audio;
use crate::gfx::{DrawList, Gfx, Offscreen};
use crate::scene::{HandsOn, Layout, Scene};
use crate::settings::Settings;
use crate::song::{Player, Song};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{channel, sync_channel, Receiver, SyncSender};
use std::sync::Arc;
use std::time::Instant;

enum Stage {
    Audio(Receiver<Result<PathBuf, String>>),
    Video,
    Finishing(Receiver<Result<(), String>>),
}

pub struct ExportJob {
    pub out: PathBuf,
    stage: Stage,
    audio_progress: Arc<AtomicU32>,
    player: Player,
    scene: Scene,
    list: DrawList,
    off: Offscreen,
    buf: Vec<u8>,
    frame: u64,
    total: u64,
    fps: f64,
    speed: f64,
    ffmpeg: PathBuf,
    child: Option<Child>,
    tx: Option<SyncSender<Vec<u8>>>,
    writer: Option<std::thread::JoinHandle<Result<(), String>>>,
    wav: Option<PathBuf>,
    log: PathBuf,
    crf: u32,
    started: Instant,
    /// a Short: its own settings, and a fade at the end
    own: Option<Box<Settings>>,
    /// only save these frames as pictures (for checking)
    stills: Vec<u64>,
}

pub enum Step {
    Working,
    Done(PathBuf),
    Failed(String),
}

impl ExportJob {
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        gfx: &Gfx,
        s: &Settings,
        song: Song,
        font: Option<Arc<rustysynth::SoundFont>>,
        base_dir: &Path,
        ffmpeg: PathBuf,
    ) -> Result<Self, String> {
        let e = &s.export;
        let (w, h) = (e.width.clamp(320, 7680) & !1, e.height.clamp(240, 4320) & !1);
        let fps = e.fps.clamp(24, 240) as f64;
        let speed = s.playback.speed.clamp(0.1, 4.0);
        let lead = e.lead_in.max(0.0);
        let total_secs = song.duration / speed + lead + e.tail.max(0.0);
        let folder = {
            let f = Path::new(&e.folder);
            if f.is_absolute() { f.to_path_buf() } else { base_dir.join(f) }
        };
        std::fs::create_dir_all(&folder).map_err(|e| format!("can't create {}: {e}", folder.display()))?;
        let stem = Path::new(&song.name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "song".into());
        let mut out = folder.join(format!("{stem}.mp4"));
        let mut n = 2;
        while out.exists() {
            out = folder.join(format!("{stem} ({n}).mp4"));
            n += 1;
        }
        // sound first (off line, on a worker thread)
        let events: Vec<(f64, [u8; 3])> = song.events.iter().map(|ev| (ev.t / speed + lead, ev.bytes)).collect();
        let acfg = s.audio.clone();
        let loud = h > w; // phones play Shorts one after another: match their level
        let wav = folder.join(format!(".{stem}-{}.wav", std::process::id()));
        let (atx, arx) = channel();
        let prog = Arc::new(AtomicU32::new(0));
        let p2 = prog.clone();
        let wav2 = wav.clone();
        std::thread::spawn(move || {
            let pcm = match &font {
                Some(font) => audio::render_offline(font, &acfg, &events, total_secs, &|f| p2.store((f * 1000.0) as u32, Ordering::Relaxed)).map(|mut pcm| {
                    if loud {
                        audio::level(&mut pcm);
                    }
                    pcm
                }),
                None => Ok(vec![0i16; (total_secs * 48000.0) as usize * 2]), // no piano loaded: silent
            };
            let r = pcm
                .and_then(|pcm| audio::write_wav(&wav2, &pcm).map_err(|e| e.to_string()))
                .map(|_| wav2);
            let _ = atx.send(r);
        });
        let log = folder.join(format!(".{stem}-ffmpeg.log"));
        Ok(Self {
            out,
            stage: Stage::Audio(arx),
            audio_progress: prog,
            player: Player::new(song, lead * speed),
            scene: Scene::new(),
            list: DrawList::default(),
            off: gfx.offscreen(w, h),
            buf: Vec::new(),
            frame: 0,
            total: (total_secs * fps).ceil() as u64,
            fps,
            speed,
            ffmpeg,
            child: None,
            tx: None,
            writer: None,
            wav: Some(wav),
            log,
            crf: e.quality.clamp(0, 51),
            started: Instant::now(),
            own: None,
            stills: Vec::new(),
        })
    }

    /// Turn this into a Short: play it with hands, under its own settings.
    pub fn dress(&mut self, s: Settings, hands: Option<HandsOn>, title: Option<(String, String, f64, f64)>, stills: &[f64]) {
        self.scene.hands = hands;
        self.scene.title = title;
        self.stills = stills.iter().map(|t| (t * self.fps) as u64).collect();
        self.own = Some(Box::new(s));
    }

    /// 0..1 and a short status line.
    pub fn progress(&self) -> (f32, String) {
        match &self.stage {
            Stage::Audio(_) => {
                let p = self.audio_progress.load(Ordering::Relaxed) as f32 / 1000.0;
                (p * 0.05, format!("Rendering sound... {:.0}%", p * 100.0))
            }
            Stage::Video => {
                let p = self.frame as f32 / self.total.max(1) as f32;
                let el = self.started.elapsed().as_secs_f32();
                let rate = self.frame as f32 / el.max(0.01);
                let left = (self.total - self.frame.min(self.total)) as f32 / rate.max(0.1);
                (0.05 + p * 0.93, format!("Frame {} of {} ({:.0} fps, about {:.0}s left)", self.frame, self.total, rate, left))
            }
            Stage::Finishing(_) => (0.99, "Finishing the video file...".into()),
        }
    }

    fn spawn_ffmpeg(&mut self) -> Result<(), String> {
        let wav = self.wav.clone().ok_or("no audio")?;
        let logf = std::fs::File::create(&self.log).map_err(|e| e.to_string())?;
        let mut cmd = Command::new(&self.ffmpeg);
        cmd.args(["-y", "-hide_banner", "-loglevel", "error", "-f", "rawvideo"])
            .args(["-pix_fmt", if self.off.bgra { "bgra" } else { "rgba" }])
            .args(["-s", &format!("{}x{}", self.off.w, self.off.h), "-r", &format!("{}", self.fps), "-i", "-"])
            .arg("-i")
            .arg(&wav)
            .args(if self.own.is_some() {
                // a Short ends in a quick fade
                let end = self.total as f64 / self.fps;
                vec!["-vf".into(), format!("fade=t=out:st={:.2}:d=0.6", end - 0.6), "-af".into(), format!("afade=t=out:st={:.2}:d=1.4", end - 1.4)]
            } else {
                Vec::<String>::new()
            })
            .args(["-c:v", "libx264", "-preset", "medium", "-crf", &self.crf.to_string(), "-pix_fmt", "yuv420p"])
            .args(["-c:a", "aac", "-b:a", "256k", "-movflags", "+faststart", "-shortest"])
            .arg(&self.out)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::from(logf));
        no_window(&mut cmd);
        let mut child = cmd.spawn().map_err(|e| format!("can't start ffmpeg: {e}"))?;
        let mut stdin = child.stdin.take().ok_or("no ffmpeg input")?;
        let (tx, rx) = sync_channel::<Vec<u8>>(3);
        self.writer = Some(std::thread::spawn(move || {
            use std::io::Write;
            for f in rx {
                stdin.write_all(&f).map_err(|e| format!("ffmpeg stopped: {e}"))?;
            }
            Ok(())
        }));
        self.tx = Some(tx);
        self.child = Some(child);
        self.started = Instant::now();
        Ok(())
    }

    fn ffmpeg_error(&self) -> String {
        let log = std::fs::read_to_string(&self.log).unwrap_or_default();
        let last = log.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").to_string();
        if last.is_empty() { "ffmpeg failed".into() } else { format!("ffmpeg: {last}") }
    }

    /// Do some work; call every frame. Spends at most about `budget_ms`.
    pub fn step(&mut self, gfx: &mut Gfx, s: &Settings, budget_ms: f64) -> Step {
        let own = self.own.take();
        let r = self.work(gfx, own.as_deref().unwrap_or(s), budget_ms);
        self.own = own;
        r
    }

    fn work(&mut self, gfx: &mut Gfx, s: &Settings, budget_ms: f64) -> Step {
        let t0 = Instant::now();
        match &self.stage {
            Stage::Audio(rx) => match rx.try_recv() {
                Ok(Ok(_)) => {
                    if !self.stills.is_empty() {
                        self.stage = Stage::Video;
                        return Step::Working;
                    }
                    if let Err(e) = self.spawn_ffmpeg() {
                        return self.fail(e);
                    }
                    self.stage = Stage::Video;
                }
                Ok(Err(e)) => return self.fail(format!("sound: {e}")),
                Err(_) => {}
            },
            Stage::Video => {
                let dt = 1.0 / self.fps;
                let has_bg = gfx.has_background();
                let lay = Layout::new(s, self.off.w as f32, self.off.h as f32);
                let mut due = Vec::new();
                while self.frame < self.total && t0.elapsed().as_secs_f64() * 1000.0 < budget_ms {
                    let now = self.frame as f64 * dt;
                    due.clear();
                    self.player.advance(dt * self.speed, f64::INFINITY, &mut due);
                    for ev in &due {
                        self.scene.midi(ev.bytes, now, true, s);
                    }
                    self.scene.update(now, dt as f32, s, &lay);
                    self.scene.build(now, s, &lay, Some(&self.player), None, has_bg, &mut self.list);
                    self.list.dt = dt as f32;
                    if !self.stills.is_empty() {
                        // smoke and particles need every frame simulated, but only these drawn
                        if self.stills.contains(&self.frame) {
                            gfx.render_offscreen(&mut self.off, &self.list, s, now as f32, &mut self.buf);
                            self.save_still();
                        }
                        self.frame += 1;
                        continue;
                    }
                    gfx.render_offscreen(&mut self.off, &self.list, s, now as f32, &mut self.buf);
                    let Some(tx) = &self.tx else { break };
                    if tx.send(std::mem::take(&mut self.buf)).is_err() {
                        let e = self.ffmpeg_error();
                        return self.fail(e);
                    }
                    self.frame += 1;
                }
                if self.frame >= self.total {
                    // close the pipe and wait for ffmpeg on a thread
                    self.tx = None;
                    let writer = self.writer.take();
                    let child = self.child.take();
                    let (dtx, drx) = channel();
                    std::thread::spawn(move || {
                        let w = writer.map(|w| w.join().unwrap_or(Err("writer crashed".into()))).unwrap_or(Ok(()));
                        let st = child.map(|mut c| c.wait());
                        let r = match (w, st) {
                            (Err(e), _) => Err(e),
                            (_, Some(Ok(st))) if !st.success() => Err(format!("ffmpeg exited with {st}")),
                            (_, Some(Err(e))) => Err(e.to_string()),
                            _ => Ok(()),
                        };
                        let _ = dtx.send(r);
                    });
                    self.stage = Stage::Finishing(drx);
                }
            }
            Stage::Finishing(rx) => match rx.try_recv() {
                Ok(Ok(())) => {
                    self.cleanup();
                    let _ = std::fs::remove_file(&self.log);
                    return Step::Done(self.out.clone());
                }
                Ok(Err(e)) => {
                    let msg = format!("{e} ({})", self.ffmpeg_error());
                    return self.fail(msg);
                }
                Err(_) => {}
            },
        }
        Step::Working
    }

    fn save_still(&self) {
        let mut px = self.buf.clone();
        if self.off.bgra {
            px.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
        }
        px.chunks_exact_mut(4).for_each(|p| p[3] = 255);
        let name = self.out.with_extension("").to_string_lossy().into_owned();
        if let Some(img) = image::RgbaImage::from_raw(self.off.w, self.off.h, px) {
            let _ = img.save(format!("{name} {:.2}s.png", self.frame as f64 / self.fps));
        }
    }

    fn cleanup(&mut self) {
        if let Some(w) = self.wav.take() {
            let _ = std::fs::remove_file(w);
        }
    }

    fn fail(&mut self, e: String) -> Step {
        self.cancel();
        Step::Failed(e)
    }

    /// Stop and delete the partial video.
    pub fn cancel(&mut self) {
        self.tx = None;
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        let _ = std::fs::remove_file(&self.out);
        self.cleanup();
    }
}

impl Drop for ExportJob {
    fn drop(&mut self) {
        if self.child.is_some() {
            self.cancel();
        }
        self.cleanup();
    }
}

#[cfg(windows)]
pub fn no_window(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
}
#[cfg(not(windows))]
pub fn no_window(_cmd: &mut Command) {}

fn works(p: &Path) -> bool {
    let mut c = Command::new(p);
    c.arg("-version").stdout(Stdio::null()).stderr(Stdio::null());
    no_window(&mut c);
    c.status().map(|s| s.success()).unwrap_or(false)
}

/// Find ffmpeg: the configured path, next to the app, then on PATH.
pub fn find_ffmpeg(configured: &str, base_dir: &Path) -> Option<PathBuf> {
    let exe = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    let mut cands: Vec<PathBuf> = Vec::new();
    if !configured.trim().is_empty() {
        cands.push(PathBuf::from(configured.trim()));
    }
    cands.push(base_dir.join(exe));
    cands.push(base_dir.join("ffmpeg").join("bin").join(exe));
    if let Ok(dir) = std::env::current_exe() {
        if let Some(d) = dir.parent() {
            cands.push(d.join(exe));
        }
    }
    cands.push(PathBuf::from(exe));
    cands.into_iter().find(|p| works(p))
}

/// Download a Windows build of ffmpeg next to the app (uses the curl and tar that come with
/// Windows 10 and 11). Runs on a thread; the result says where ffmpeg ended up.
pub fn download_ffmpeg(base_dir: PathBuf) -> Receiver<Result<PathBuf, String>> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let r = (|| -> Result<PathBuf, String> {
            let zip = base_dir.join("ffmpeg-download.zip");
            let tmp = base_dir.join("ffmpeg-download");
            let urls = [
                "https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip",
                "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip",
            ];
            let mut ok = false;
            for u in urls {
                let mut c = Command::new("curl");
                c.args(["-L", "--fail", "-s", "-o"]).arg(&zip).arg(u);
                no_window(&mut c);
                if c.status().map(|s| s.success()).unwrap_or(false) {
                    ok = true;
                    break;
                }
            }
            if !ok {
                return Err("download failed (no internet, or blocked)".into());
            }
            let _ = std::fs::remove_dir_all(&tmp);
            std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
            let mut c = Command::new("tar");
            c.arg("-xf").arg(&zip).arg("-C").arg(&tmp);
            no_window(&mut c);
            if !c.status().map(|s| s.success()).unwrap_or(false) {
                return Err("couldn't unpack the download".into());
            }
            let exe = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
            let found = walk(&tmp, exe).ok_or("ffmpeg not found in the download")?;
            let dest = base_dir.join(exe);
            std::fs::copy(&found, &dest).map_err(|e| e.to_string())?;
            let _ = std::fs::remove_dir_all(&tmp);
            let _ = std::fs::remove_file(&zip);
            Ok(dest)
        })();
        let _ = tx.send(r);
    });
    rx
}

fn walk(dir: &Path, name: &str) -> Option<PathBuf> {
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let p = e.path();
        if p.is_dir() {
            if let Some(f) = walk(&p, name) {
                return Some(f);
            }
        } else if p.file_name().is_some_and(|n| n.eq_ignore_ascii_case(name)) {
            return Some(p);
        }
    }
    None
}
