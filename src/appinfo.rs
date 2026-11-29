//! The app's name and where it is published (used by the window title, the updater and the
//! piano-sound download).

pub const NAME: &str = "Keyfall";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const REPO_OWNER: &str = "sjpagano";
pub const REPO_NAME: &str = "keyfall";

pub fn repo_url() -> String {
    format!("https://github.com/{REPO_OWNER}/{REPO_NAME}")
}

/// The piano SoundFont lives on its own release so app updates stay small.
pub const SOUND_TAG: &str = "piano-sound";
pub const SOUND_FILE: &str = "Grand-Piano.sf2";

pub fn sound_url() -> String {
    format!("{}/releases/download/{SOUND_TAG}/{SOUND_FILE}", repo_url())
}
