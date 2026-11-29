//! Video backgrounds: ffmpeg decodes the file (looping, at its own frame rate) into raw frames on a
//! background thread; the render loop just uploads the newest one when it arrives.

use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{sync_channel, Receiver};

pub const W: u32 = 1280;
pub const H: u32 = 720;

pub fn is_video(path: &str) -> bool {
    let ext = Path::new(path).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    matches!(ext.as_str(), "mp4" | "mov" | "m4v" | "webm" | "mkv" | "avi" | "gif" | "wmv")
}

pub struct VideoBg {
    child: Child,
    rx: Receiver<Vec<u8>>,
}

impl VideoBg {
    pub fn start(ffmpeg: &Path, file: &str) -> std::io::Result<Self> {
        let mut cmd = Command::new(ffmpeg);
        cmd.args(["-loglevel", "error", "-nostdin", "-stream_loop", "-1", "-re", "-i"])
            .arg(file)
            .args([
                "-an",
                "-vf",
                &format!("scale={W}:{H}:force_original_aspect_ratio=increase,crop={W}:{H}"),
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgba",
                "-",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        crate::export::no_window(&mut cmd);
        let mut child = cmd.spawn()?;
        let mut out = child.stdout.take().expect("piped stdout");
        // a frame or two of slack; if the renderer falls behind, frames are dropped, never queued up
        let (tx, rx) = sync_channel::<Vec<u8>>(2);
        std::thread::Builder::new().name("bg-video".into()).spawn(move || {
            let n = (W * H * 4) as usize;
            loop {
                let mut buf = vec![0u8; n];
                if out.read_exact(&mut buf).is_err() {
                    return;
                }
                if let Err(std::sync::mpsc::TrySendError::Disconnected(_)) = tx.try_send(buf) {
                    return;
                }
            }
        })?;
        Ok(Self { child, rx })
    }

    /// The newest decoded frame, if one arrived since the last call.
    pub fn latest(&self) -> Option<Vec<u8>> {
        let mut last = None;
        while let Ok(f) = self.rx.try_recv() {
            last = Some(f);
        }
        last
    }
}

impl Drop for VideoBg {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
