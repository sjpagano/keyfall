//! Settings: one TOML file (`config.toml`) plus optional presets that override parts of it.
//! Every field has a default, so config files and presets only need the values they change.
//! The config file is hot-reloaded: save it in any editor and the change shows up instantly.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// Config format version, used to migrate older files.
    #[serde(default)]
    pub version: u32,
    pub midi: MidiCfg,
    pub audio: AudioCfg,
    pub display: DisplayCfg,
    pub layout: LayoutCfg,
    pub notes: NotesCfg,
    pub colors: ColorsCfg,
    pub keys: KeysCfg,
    pub labels: LabelsCfg,
    pub learn: LearnCfg,
    pub export: ExportCfg,
    pub clips: ClipsCfg,
    pub metronome: MetronomeCfg,
    pub particles: ParticlesCfg,
    pub ripples: RipplesCfg,
    pub smoke: SmokeCfg,
    pub background: BackgroundCfg,
    pub bloom: BloomCfg,
    pub post: PostCfg,
    pub playback: PlaybackCfg,
    pub recording: RecordingCfg,
    pub updates: UpdatesCfg,
    pub library: LibraryCfg,
    pub together: TogetherCfg,
    pub theory: TheoryCfg,
    pub drills: DrillCfg,
    pub reflex: ReflexCfg,
    pub flow: FlowCfg,
    pub daily: DailyCfg,
    pub pedal: PedalCfg,
    pub tutorial: TutorialCfg,
}

/// Learning from a tutorial video: the video plays behind the notes with its keyboard lined up
/// with yours.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TutorialCfg {
    /// The video's sound, 0..2.
    pub volume: f32,
    /// The video's brightness, 0..1.5.
    pub brightness: f32,
    /// How solid your keyboard is over the video, 0..1 (lower it to see the video's own keys).
    pub key_opacity: f32,
    /// Light up your keys as the video's keys light up.
    pub light_keys: bool,
    /// A piano key pauses the video or song (one press) and rewinds it 5 s (two quick ones).
    pub piano_key_on: bool,
    /// Which key does that (21 = A0, the lowest of 88).
    pub piano_key: u8,
    /// Where videos fetched from a link are saved (relative to the app folder unless absolute).
    pub folder: String,
    /// The link box's text.
    pub last_url: String,
    /// Videos opened lately, newest first.
    pub recent: Vec<String>,
    /// Each video's line-up, checkpoints and speed (by file path).
    pub videos: std::collections::BTreeMap<String, VideoPrefs>,
}
impl Default for TutorialCfg {
    fn default() -> Self {
        Self { volume: 1.0, brightness: 1.0, key_opacity: 0.7, light_keys: true, piano_key_on: false, piano_key: 21, folder: "tutorials".into(), last_url: String::new(), recent: Vec::new(), videos: Default::default() }
    }
}

/// Where the keyboard is in a tutorial video. Edges are fractions of the video's width and
/// height; `lo` and `hi` are the lowest and highest white keys shown (MIDI note numbers).
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct VideoKeys {
    /// left edge of the lowest white key
    pub left: f32,
    /// right edge of the highest white key
    pub right: f32,
    /// top of the keys, where the notes land
    pub top: f32,
    pub lo: u8,
    pub hi: u8,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Checkpoint {
    /// seconds into the video
    pub t: f64,
    pub name: String,
}
impl Default for Checkpoint {
    fn default() -> Self {
        Self { t: 0.0, name: String::new() }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct VideoPrefs {
    pub title: String,
    /// the link it came from, if any
    pub url: String,
    pub keys: Option<VideoKeys>,
    /// sorted by time
    pub checkpoints: Vec<Checkpoint>,
    pub speed: f64,
    /// where it was left
    pub last_pos: f64,
}
impl Default for VideoPrefs {
    fn default() -> Self {
        Self { title: String::new(), url: String::new(), keys: None, checkpoints: Vec::new(), speed: 1.0, last_pos: 0.0 }
    }
}

/// The chord wheel and the scale, arpeggio and improvising trainers.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TheoryCfg {
    /// Show the circle-of-fifths wheel with the keys you hold and the chord's name.
    pub wheel: bool,
    /// Wheel size multiplier.
    pub wheel_size: f32,
    /// Which top corner the wheel sits in: "left" or "right".
    pub wheel_side: String,
    /// Trainer: "off", "scale", "arpeggio", "improvise" or "pedal".
    pub mode: String,
    /// The key, as a pitch class (0 = C, 1 = C#/Db ... 11 = B).
    pub key: u8,
    /// Scale id (see theory::SCALES): "major", "minor", "blues"...
    pub scale: String,
    /// Arpeggio id (see theory::ARPS): "key", "maj", "min7"...
    pub arp: String,
    /// How many octaves a run covers (1 to 3).
    pub octaves: u8,
    /// Come back down after going up.
    pub updown: bool,
    /// How to practice a run: "guided" (the next key glows), "falling" (falling notes, scored
    /// like a song), "memory" (no hints) or "tour" (a clean run moves on around the circle).
    pub style: String,
    /// Falling notes: tempo in beats per minute (one note per beat).
    pub fall_bpm: f32,
    /// Falling notes: wait for each key (true) or keep going and score timing (false).
    pub fall_wait: bool,
    /// Light up the next key to press (and the scale's keys when improvising).
    pub hints: bool,
    /// Improvising: soft chords to play over.
    pub backing: bool,
    /// Backing chord progression id (see theory::PROGRESSIONS).
    pub progression: String,
    /// Backing tempo, beats per minute (one chord per 4 beats).
    pub bpm: f32,
}
impl Default for TheoryCfg {
    fn default() -> Self {
        Self {
            wheel: false,
            wheel_size: 1.0,
            wheel_side: "left".into(),
            mode: "off".into(),
            key: 0,
            scale: "major".into(),
            arp: "key".into(),
            octaves: 1,
            updown: true,
            style: "guided".into(),
            fall_bpm: 80.0,
            fall_wait: true,
            hints: true,
            backing: true,
            progression: "pop".into(),
            bpm: 80.0,
        }
    }
}

/// Ear and sight-reading drills.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct DrillCfg {
    /// Ear training: "note", "interval", "chord" or "melody".
    pub ear: String,
    /// 0 easy, 1 medium, 2 hard.
    pub ear_level: u8,
    /// Sight-reading: "note", "chord" or "bar".
    pub read: String,
    pub read_level: u8,
    /// The key, as a pitch class (0 = C ... 11 = B).
    pub key: u8,
    pub minor: bool,
    /// A new key every question.
    pub any_key: bool,
    /// Sight-reading: "right", "left" or "both".
    pub hands: String,
    /// How many bars to read at a time (1, 2 or 4).
    pub bars: u8,
    /// Read with a count-in and a steady beat (true) or at your own pace (false).
    pub timed: bool,
    pub bpm: f32,
    /// Best round of each drill, out of 10.
    pub best: std::collections::BTreeMap<String, u8>,
}
impl Default for DrillCfg {
    fn default() -> Self {
        Self {
            ear: "note".into(),
            ear_level: 0,
            read: "bar".into(),
            read_level: 0,
            key: 0,
            minor: false,
            any_key: false,
            hands: "right".into(),
            bars: 2,
            timed: false,
            bpm: 60.0,
            best: Default::default(),
        }
    }
}

/// "Know your keys": quick questions about what's in a key.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ReflexCfg {
    /// "mix", "black", "in", "degree" or "chord".
    pub what: String,
    /// Every key, a new one each question (false: only `key`).
    pub all_keys: bool,
    pub key: u8,
    pub minor: bool,
    /// How long an answer may take and still count as known: "relaxed", "normal" or "quick".
    pub pace: String,
}
impl ReflexCfg {
    pub fn pace_factor(&self) -> f32 {
        match self.pace.as_str() {
            "relaxed" => 1.6,
            "quick" => 0.6,
            _ => 1.0,
        }
    }
}
impl Default for ReflexCfg {
    fn default() -> Self {
        Self { what: "mix".into(), all_keys: true, key: 2, minor: false, pace: "normal".into() }
    }
}

/// Nonstop sight-reading.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct FlowCfg {
    /// "right", "left" or "both".
    pub hands: String,
    /// 0 easy, 1 medium, 2 hard.
    pub level: u8,
    pub bpm: f32,
    /// Tempo and level follow how well it goes.
    pub adapt: bool,
    /// How many beats before they're played the notes vanish (below 0: never).
    pub vanish: f32,
    /// Lines before the key changes (0: stay in `key`).
    pub key_every: u8,
    pub key: u8,
    pub minor: bool,
    pub clicks: bool,
}
impl Default for FlowCfg {
    fn default() -> Self {
        Self { hands: "right".into(), level: 0, bpm: 60.0, adapt: true, vanish: 0.0, key_every: 4, key: 0, minor: false, clicks: true }
    }
}

/// The daily session: keys, a tune in new keys, then nonstop reading.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct DailyCfg {
    pub minutes: u32,
}
impl Default for DailyCfg {
    fn default() -> Self {
        Self { minutes: 15 }
    }
}

/// Pedal practice (when the trainer is "pedal"; the key is `theory.key`).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PedalCfg {
    /// "guided" (step by step, no tempo), "beat" (with a click), "free" (coach any playing) or
    /// "half" (half pedaling, with the continuous pedal).
    pub style: String,
    /// "single" (one-finger scale), "chords" or "broken" (broken chords).
    pub what: String,
    pub minor: bool,
    /// Chord progression id (see theory::PROGRESSIONS).
    pub progression: String,
    /// With the beat: beats per minute (a chord lasts four beats).
    pub bpm: f32,
    /// With the beat: a little faster after each three-star round.
    pub speed_up: bool,
    /// Half pedaling: "find" (hold the pedal at a depth) or "bass" (clear chords, keep the bass).
    pub half: String,
}
impl Default for PedalCfg {
    fn default() -> Self {
        Self { style: "guided".into(), what: "chords".into(), minor: false, progression: "pop".into(), bpm: 60.0, speed_up: true, half: "find".into() }
    }
}

/// Play together: rooms with other Keyfalls.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TogetherCfg {
    /// Your name as others see it.
    pub name: String,
    /// Your color as others see it ("#rrggbb").
    pub color: String,
    /// Hosting: everyone on one piano (true) or each on their own piano (false).
    pub shared: bool,
    /// The address joined last time.
    pub last_address: String,
    /// Each on their own piano: a keyboard per player, stacked (yours at the bottom).
    pub stack: bool,
}
impl Default for TogetherCfg {
    fn default() -> Self {
        let name = std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_default();
        let name: String = name.chars().take(20).collect();
        Self { name: if name.is_empty() { "Player".into() } else { name }, color: "#3dd6ff".into(), shared: false, last_address: String::new(), stack: true }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct LibraryCfg {
    /// Songs opened lately, newest first.
    pub recent: Vec<String>,
    /// Extra folders to list songs from.
    pub folders: Vec<String>,
    /// Starred songs (paths).
    pub favorites: Vec<String>,
    /// Library sections folded shut.
    pub collapsed: Vec<String>,
    /// What each song was last played with (by path).
    pub songs: std::collections::BTreeMap<String, SongPrefs>,
}

/// One song's own speed, practice loop, hand and transpose.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SongPrefs {
    pub speed: f64,
    pub loop_a: f64,
    pub loop_b: f64,
    pub loop_section: bool,
    pub hands: String,
    pub transpose: i32,
}
impl Default for SongPrefs {
    fn default() -> Self {
        Self { speed: 1.0, loop_a: 0.0, loop_b: 0.0, loop_section: false, hands: "both".into(), transpose: 0 }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct MidiCfg {
    /// Connect only to inputs whose name contains this text (case-insensitive). Empty = all inputs.
    pub input_filter: String,
    /// Optional MIDI output (name substring) that file playback is also sent to, e.g. your digital piano.
    pub playback_output: String,
    /// Play with the computer keyboard (F2 toggles): Z S X D C... is the lower octave,
    /// Q 2 W 3 E... the upper one. Shift is the sustain pedal, Page Up/Down shift the octave.
    pub computer_keyboard: bool,
    /// Octave of the Z key (3 = C3, an octave below middle C).
    pub keyboard_octave: i32,
    /// How hard the computer keys play, 1..127.
    pub keyboard_velocity: u8,
    /// Continuous pedal: what your pedal sends when it's up and when it's all the way down (0..127,
    /// set by the calibration; up can be the higher one).
    pub pedal_up: u8,
    pub pedal_down: u8,
    /// How far down the pedal is halfway for you, 0.2..0.8 of its travel.
    pub pedal_half: f32,
    pub pedal_calibrated: bool,
}
impl Default for MidiCfg {
    fn default() -> Self {
        Self {
            input_filter: String::new(),
            playback_output: String::new(),
            computer_keyboard: true,
            keyboard_octave: 3,
            keyboard_velocity: 96,
            pedal_up: 0,
            pedal_down: 127,
            pedal_half: 0.5,
            pedal_calibrated: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AudioCfg {
    pub enabled: bool,
    /// Path to an .sf2 SoundFont. Empty = find one automatically (the soundfonts folder next to the app).
    pub soundfont: String,
    /// Play what you play on the MIDI keyboard through the built-in synth.
    /// Turn off if your piano makes its own sound.
    pub play_live_input: bool,
    /// Play loaded MIDI files through the built-in synth.
    pub play_files: bool,
    pub volume: f32,
    /// Extra gain in dB before the limiter (SoundFont pianos are often recorded quietly).
    pub gain_db: f32,
    /// Bass / treble shelving EQ in dB (shelves at 200 Hz and 4 kHz).
    pub eq_low_db: f32,
    pub eq_high_db: f32,
    /// Peak limiter so loud chords never distort.
    pub limiter: bool,
    /// Soundfonts picked before (for the quick switcher).
    pub recent_soundfonts: Vec<String>,
    /// Audio buffer in frames. Smaller = lower latency. 0 = device default.
    pub buffer_frames: u32,
    /// Output device name substring. Empty = system default.
    pub device: String,
    pub max_polyphony: usize,
    /// Sample interpolation: "cubic" (cleaner, keeps the top end) or "linear" (older, duller).
    pub interpolation: String,
    /// When a key is struck again while it still rings (under the pedal), the old strike fades out
    /// over this many ms, like a real hammer re-striking the string. 0 = let them pile up.
    pub retrigger_fade_ms: f32,
    /// How much louder hard notes are than soft ones. 2.0 = SoundFont standard (soft notes very
    /// quiet), 1.0 = gentler, so soft playing is fuller and you don't have to hit hard to be heard.
    pub dynamics: f32,
    /// Stereo spread of the piano itself (before reverb). 1.0 = as recorded, 0 = mono.
    pub stereo_width: f32,
    /// Below this frequency the piano is mono (centered bass, like most mixed piano videos). 0 = off.
    pub mono_bass_hz: f32,
    /// Multiplies how long notes ring after you let go of a key. 1.0 = as the SoundFont says.
    pub release_scale: f32,
    /// Continuous pedal: a partly pressed sustain pedal lets held notes fade (half pedaling), instead
    /// of the pedal being only on or off. `midi.pedal_*` fit it to the pedal.
    pub half_pedal: bool,
    pub reverb: ReverbCfg,
}
impl Default for AudioCfg {
    fn default() -> Self {
        Self {
            enabled: true,
            soundfont: String::new(),
            play_live_input: true,
            play_files: true,
            volume: 0.9,
            gain_db: 3.2,
            eq_low_db: 0.0,
            eq_high_db: -1.0,
            limiter: true,
            recent_soundfonts: Vec::new(),
            buffer_frames: 128,
            device: String::new(),
            max_polyphony: 128,
            interpolation: "cubic".into(),
            retrigger_fade_ms: 60.0,
            dynamics: 1.0,
            stereo_width: 0.9,
            mono_bass_hz: 0.0,
            release_scale: 2.0,
            half_pedal: false,
            reverb: ReverbCfg::default(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ReverbCfg {
    pub enabled: bool,
    /// Approximate decay time in seconds (RT60).
    pub decay: f32,
    /// Wet level, 0..1.
    pub wet: f32,
    /// Dry level, 0..1.
    pub dry: f32,
    /// High-frequency damping, 0..1 (higher = darker tail).
    pub damping: f32,
    /// Stereo width, 0..1.
    pub width: f32,
    /// Delay before the reverb starts, in ms. Keeps note attacks clear.
    pub predelay_ms: f32,
    /// Bass below this frequency is kept out of the reverb (the main cause of mud).
    pub low_cut_hz: f32,
}
impl Default for ReverbCfg {
    fn default() -> Self {
        Self {
            enabled: true,
            decay: 2.2,
            wet: 0.3,
            dry: 1.0,
            damping: 0.5,
            width: 1.0,
            predelay_ms: 12.0,
            low_cut_hz: 110.0,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct DisplayCfg {
    /// "mailbox" (low latency, no tearing; default), "immediate" (lowest latency, tears), "fifo" (vsync), "auto".
    pub present_mode: String,
    /// Frame cap; 0 = uncapped (lowest latency). A cap of N fps adds at most 1/N s of latency.
    pub max_fps: u32,
    /// "auto", "dx12", "vulkan", "gl".
    pub backend: String,
    pub fullscreen: bool,
    /// Frames the GPU may queue. 1 = lowest latency.
    pub frame_latency: u32,
    pub show_stats_in_title: bool,
    /// The first-run welcome card was dismissed.
    pub welcome_done: bool,
    /// File name of the built-in or saved look picked last (shown as picked in the menu).
    pub look: String,
    /// Size of the settings menu.
    pub ui_scale: f32,
    /// How much of what's behind the menus shows through their frosted glass (0 solid .. 1 clear).
    pub glass_clarity: f32,
}
impl Default for DisplayCfg {
    fn default() -> Self {
        Self {
            present_mode: "mailbox".into(),
            max_fps: 0,
            backend: "auto".into(),
            fullscreen: false,
            frame_latency: 1,
            show_stats_in_title: false,
            welcome_done: false,
            look: String::new(),
            ui_scale: 1.0,
            glass_clarity: 0.75,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct LayoutCfg {
    /// Keyboard height as a fraction of window height (used when key_length is 0).
    pub keyboard_height: f32,
    /// White key length as a multiple of its width (a real piano is about 6.4). Keeps the keys
    /// in proportion at any window size. 0 = use keyboard_height instead.
    pub key_length: f32,
    /// "bottom" or "top".
    pub keyboard_position: String,
    pub first_key: u8,
    pub last_key: u8,
    pub show_keyboard: bool,
    pub octave_lines: bool,
    pub octave_line_color: String,
    pub octave_line_alpha: f32,
}
impl Default for LayoutCfg {
    fn default() -> Self {
        Self {
            keyboard_height: 0.14,
            key_length: 5.8,
            keyboard_position: "bottom".into(),
            first_key: 21,
            last_key: 108,
            show_keyboard: true,
            octave_lines: false,
            octave_line_color: "#ffffff".into(),
            octave_line_alpha: 0.05,
        }
    }
}

/// Metronome clicks (follow the MIDI file's tempo when a song plays).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct MetronomeCfg {
    /// Click on every beat.
    pub enabled: bool,
    /// One bar of clicks before the song (and before each loop of a practice section).
    pub count_in: bool,
    pub volume: f32,
    /// Tempo when no song is playing (or the file has no tempo).
    pub bpm: f64,
    pub beats_per_bar: u32,
    /// Flash a small beat light on screen.
    pub visual: bool,
}
impl Default for MetronomeCfg {
    fn default() -> Self {
        Self { enabled: false, count_in: true, volume: 0.6, bpm: 100.0, beats_per_bar: 4, visual: true }
    }
}

/// Instant replay of your own playing.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ClipsCfg {
    /// Keep what you play in memory so you can clip it afterwards.
    pub enabled: bool,
    /// How far back to keep, in minutes.
    pub keep_minutes: f64,
    /// Where saved clips go (relative to the app folder unless absolute).
    pub folder: String,
}
impl Default for ClipsCfg {
    fn default() -> Self {
        Self { enabled: true, keep_minutes: 10.0, folder: "clips".into() }
    }
}

/// Video export of a MIDI file.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ExportCfg {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// x264 quality: lower is better and bigger (18 looks like the original, 23 is smaller).
    pub quality: u32,
    /// Where videos go (relative to the app folder unless absolute).
    pub folder: String,
    /// Path to ffmpeg; empty = next to the app, then on PATH.
    pub ffmpeg: String,
    /// Seconds of empty lead-in before the first note, and after the last one.
    pub lead_in: f64,
    pub tail: f64,
}
impl Default for ExportCfg {
    fn default() -> Self {
        Self {
            width: 1920,
            height: 1080,
            fps: 60,
            quality: 18,
            folder: "videos".into(),
            ffmpeg: String::new(),
            lead_in: 2.0,
            tail: 3.0,
        }
    }
}

/// Learning mode for MIDI files.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct LearnCfg {
    /// "off", "play" (play along with a score) or "wait" (the song waits for the right notes).
    pub mode: String,
    /// The learning mode last picked ("play" or "wait"): what Learn opens a song with.
    pub last_mode: String,
    /// Which part you play: "both", "right" or "left". The other hand plays itself.
    pub hands: String,
    /// How hands are told apart: "auto", "tracks", "channels" or "pitch" (split at split_note).
    pub hand_split: String,
    pub split_note: u8,
    /// Also hear the notes you are supposed to play (otherwise only your own playing sounds).
    pub hear_my_part: bool,
    /// Fade the other hand's notes so yours stand out.
    pub dim_other_hand: bool,
    /// Light up the keys you need to press next (wait mode).
    pub hints: bool,
    /// Timing windows, in ms either side of the note (at any speed).
    pub perfect_ms: f32,
    pub good_ms: f32,
    /// Shifts the judgement if your setup has latency: + means you tend to play late.
    pub offset_ms: f32,
    /// Show the score and hit feedback on screen.
    pub show_score: bool,
    /// Repeat the section between loop_a and loop_b (seconds).
    pub loop_section: bool,
    pub loop_a: f64,
    pub loop_b: f64,
    /// After each pass of the loop scoring at least auto_speed_target, raise the speed a step.
    pub auto_speed: bool,
    pub auto_speed_target: f32,
    pub auto_speed_step: f64,
    /// Scrolling grand staff at the top of the screen showing the song's upcoming notes.
    pub sheet_music: bool,
    /// How many seconds ahead the staff shows.
    pub sheet_seconds: f32,
    /// "page" (printed music, a few lines at a time) or "staff" (one scrolling grand staff).
    pub sheet_view: String,
    /// Share of the space above the keys the page takes (0.4 to 1).
    pub page_height: f32,
    /// Finger numbers on the sheet music (from the file, otherwise worked out).
    pub fingers: bool,
}
impl Default for LearnCfg {
    fn default() -> Self {
        Self {
            mode: "off".into(),
            last_mode: "wait".into(),
            hands: "both".into(),
            hand_split: "auto".into(),
            split_note: 60,
            hear_my_part: false,
            dim_other_hand: true,
            hints: true,
            perfect_ms: 70.0,
            good_ms: 160.0,
            offset_ms: 0.0,
            show_score: true,
            loop_section: false,
            loop_a: 0.0,
            loop_b: 0.0,
            auto_speed: false,
            auto_speed_target: 0.9,
            auto_speed_step: 0.05,
            sheet_music: false,
            sheet_seconds: 5.0,
            sheet_view: "page".into(),
            page_height: 1.0,
            fingers: true,
        }
    }
}

/// Note names for learning: on the falling notes and/or on the keys.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct LabelsCfg {
    /// Show the note name on each falling note.
    pub on_notes: bool,
    /// Names on the keyboard: "off", "pressed" (only keys being played), "c" (every C),
    /// "white" (all white keys) or "all".
    pub on_keys: String,
    /// "letters" (C D E) or "solfege" (Do Re Mi).
    pub naming: String,
    /// Black keys as "sharps" (C#) or "flats" (Db).
    pub accidentals: String,
    /// Add the octave number (C4 is middle C).
    pub octave: bool,
    /// Text size multiplier.
    pub size: f32,
    /// Show the name of the chord being played (C, Am7, F/A...).
    pub chords: bool,
    /// Show when the sustain pedal is down (a lamp at the left, above the keys).
    pub pedal: bool,
    /// Finger numbers on the falling notes of a song.
    pub fingers: bool,
}
impl Default for LabelsCfg {
    fn default() -> Self {
        Self {
            on_notes: false,
            on_keys: "off".into(),
            naming: "letters".into(),
            accidentals: "sharps".into(),
            octave: false,
            size: 1.0,
            chords: false,
            pedal: false,
            fingers: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct NotesCfg {
    pub enabled: bool,
    /// Pixels per second the notes travel.
    pub speed: f32,
    pub corner_radius: f32,
    /// Horizontal gap between a note bar and the key edges, in pixels.
    pub gap: f32,
    pub glow_size: f32,
    pub glow_strength: f32,
    /// HDR brightness multiplier (values above ~1 feed the bloom).
    pub emissive: f32,
    /// Extra brightness right at note-on, decaying quickly.
    pub attack_flash: f32,
    /// Fraction of the travel area after which notes start fading out (live mode).
    pub fade_start: f32,
    /// Keep bars growing while the sustain pedal holds the note.
    pub sustain_extends: bool,
    /// Bright rim along the bar edge, 0..1.
    pub edge_highlight: f32,
    /// Darken the trailing end of each bar, 0..1.
    pub gradient: f32,
    /// Outline width in px (0 = off).
    pub outline: f32,
    /// Outline brightness multiplier.
    pub outline_brightness: f32,
    /// "solid", "neon" (white-hot core), "glass" (see-through with bright edges), "gem" (beveled, sparkling),
    /// "hollow" (outline only; width from `outline`, min 1.6 px), "comet" (glowing head, tapering tail),
    /// "bubble" (see-through capsule with an iridescent rim).
    pub style: String,
    /// Strength of the style's highlight (neon core, glass shine, gem sparkle), 0..2.
    pub style_amount: f32,
    /// Procedural pattern inside each note: "none", "facets" (crystal cells), "plasma" (flowing energy),
    /// "marble", "frost", "silk", "stardust". The pattern is fixed to the note and moves with it.
    pub texture: String,
    /// How strongly the pattern shows, 0..1.5.
    pub texture_amount: f32,
    /// Pattern size multiplier.
    pub texture_scale: f32,
    /// How fast the pattern flows and sparkles.
    pub texture_speed: f32,
    /// Rounded 3D bevel with a highlight and specular glint, 0..1.5.
    pub bevel: f32,
    /// Light glowing inward from the note's edges, 0..2.
    pub inner_glow: f32,
    /// Notes heat up and brighten as they near the keyboard, 0..2.
    pub approach_glow: f32,
    /// How far from the keyboard the heating starts, as a fraction of the note area.
    pub approach_range: f32,
    /// White-hot band where a sounding note touches the keys, 0..2.
    pub contact_flash: f32,
    /// Color of the glow around notes ("" = the note's own color).
    pub glow_color: String,
    /// Color of the outline ("" = a brighter version of the note color).
    pub outline_color: String,
}
impl Default for NotesCfg {
    fn default() -> Self {
        Self {
            enabled: true,
            speed: 220.0,
            corner_radius: 5.0,
            gap: 1.5,
            glow_size: 14.0,
            glow_strength: 0.55,
            emissive: 1.5,
            attack_flash: 1.2,
            fade_start: 0.55,
            sustain_extends: false,
            edge_highlight: 0.35,
            gradient: 0.25,
            outline: 0.0,
            outline_brightness: 1.8,
            style: "solid".into(),
            style_amount: 1.0,
            texture: "none".into(),
            texture_amount: 0.7,
            texture_scale: 1.0,
            texture_speed: 1.0,
            bevel: 0.0,
            inner_glow: 0.0,
            approach_glow: 0.0,
            approach_range: 0.2,
            contact_flash: 0.6,
            glow_color: String::new(),
            outline_color: String::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ColorsCfg {
    /// "hands", "single", "velocity", "palette", "rainbow", "chromatic", "fifths", "channel".
    pub scheme: String,
    /// Color stops blended smoothly from the lowest key to the highest (scheme = "palette").
    /// Also used by particles with color_mode = "palette".
    pub palette: Vec<String>,
    pub single: String,
    pub left_hand: String,
    pub right_hand: String,
    /// Notes below this MIDI number use the left-hand color (60 = middle C).
    pub split_note: u8,
    pub velocity_low: String,
    pub velocity_high: String,
    pub saturation: f32,
    pub hue_offset: f32,
    /// Colors per MIDI channel (scheme = "channel"); cycles if fewer than 16.
    pub channel_palette: Vec<String>,
    /// How much soft notes are dimmed, 0..1.
    pub velocity_brightness: f32,
    /// Notes on black keys are multiplied by this, so they read apart from neighbors.
    pub black_key_shade: f32,
    /// scheme = "screen": notes take their color from their height on screen, shifting from
    /// `screen_top` (far from the keys) to `screen_bottom` (at the keys) as they fall.
    pub screen_top: String,
    pub screen_bottom: String,
}
impl Default for ColorsCfg {
    fn default() -> Self {
        Self {
            scheme: "hands".into(),
            palette: vec!["#3f7cff".into(), "#9a5cff".into(), "#ff5fa8".into()],
            single: "#4fc3f7".into(),
            left_hand: "#ff4f8b".into(),
            right_hand: "#3fb8ff".into(),
            split_note: 60,
            velocity_low: "#2b4cff".into(),
            velocity_high: "#ff3030".into(),
            saturation: 0.8,
            hue_offset: 0.0,
            channel_palette: vec![
                "#3fb8ff".into(), "#ff4f8b".into(), "#7cff6b".into(), "#ffc23f".into(),
                "#b66bff".into(), "#3fffe0".into(), "#ff7a3f".into(), "#f0f0f0".into(),
            ],
            velocity_brightness: 0.45,
            black_key_shade: 0.78,
            screen_top: "#5d64f3".into(),
            screen_bottom: "#d2b2ff".into(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct KeysCfg {
    pub light_up: bool,
    /// How strongly a pressed key takes the note color, 0..1.
    pub light_intensity: f32,
    pub white_color: String,
    pub black_color: String,
    /// Glowing flare where notes meet the keyboard.
    pub flare: bool,
    pub flare_intensity: f32,
    pub flare_size: f32,
    /// Colored line along the top of the keyboard.
    pub edge_line: bool,
    pub edge_line_color: String,
    /// Makes the edge line a glowing light strip, 0 = a plain line.
    pub edge_glow: f32,
    /// Light beams shining from pressed keys.
    pub beams: bool,
    pub beam_intensity: f32,
    /// Beam width as a multiple of the key width.
    pub beam_width: f32,
    /// Beam length as a fraction of the note area.
    pub beam_length: f32,
    /// How far pressed keys sink, in px.
    pub press_depth: f32,
    /// Felt strip along the back of the keys, like a real piano.
    pub felt: bool,
    pub felt_color: String,
    /// Shadows cast by the black keys and the felt.
    pub shadows: bool,
    /// Pressed keys glow softly into the bloom.
    pub key_glow: f32,
    /// Colored light pooling along the keyboard edge, like an LED strip.
    pub led_strip: bool,
    pub led_intensity: f32,
    /// How far each key's light spreads along the strip, in key widths.
    pub led_spread: f32,
    /// Wide glow rising from the hit line, brighter while you play.
    pub horizon_glow: f32,
    pub horizon_color: String,
    /// Light from each pressed key spilling down into the keys around it.
    pub light_spill: f32,
    /// Star-shaped lens flare that flashes where each note is struck, 0..2.
    pub hit_flare: f32,
    pub hit_flare_size: f32,
    /// "realistic" (lit from above, glossy black keys) or "flat" (even light, matte black keys).
    pub look: String,
    /// Pressed keys fill with this gradient from the back to the front instead of the note color
    /// (empty = note color). Up to 4 colors.
    pub press_colors: Vec<String>,
}
impl Default for KeysCfg {
    fn default() -> Self {
        Self {
            light_up: true,
            light_intensity: 0.85,
            white_color: "#d5d4dd".into(),
            black_color: "#2b2937".into(),
            flare: true,
            flare_intensity: 1.0,
            flare_size: 1.0,
            edge_line: false,
            edge_line_color: "#7fa8ff".into(),
            edge_glow: 0.6,
            beams: false,
            beam_intensity: 0.6,
            beam_width: 2.5,
            beam_length: 0.8,
            press_depth: 2.0,
            felt: false,
            felt_color: "#24090f".into(),
            shadows: true,
            key_glow: 0.6,
            led_strip: true,
            led_intensity: 1.0,
            led_spread: 5.0,
            horizon_glow: 0.0,
            horizon_color: "#ff7a3a".into(),
            light_spill: 0.0,
            hit_flare: 0.0,
            hit_flare_size: 1.0,
            look: "flat".into(),
            press_colors: vec!["#d8f0ff".into(), "#7fc0ff".into(), "#5a7cff".into(), "#3a3cd0".into()],
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ParticlesCfg {
    pub enabled: bool,
    /// Particles spawned on each note-on (scaled by velocity).
    pub burst: u32,
    /// Particles per second while a key is held.
    pub emit_rate: f32,
    pub speed: f32,
    pub speed_jitter: f32,
    pub spread_deg: f32,
    /// Pull back toward the keyboard (px/s^2). Negative = float away.
    pub gravity: f32,
    pub drag: f32,
    pub turbulence: f32,
    pub lifetime: f32,
    pub size: f32,
    pub size_jitter: f32,
    pub brightness: f32,
    /// Blend toward white at birth, 0..1.
    pub white_core: f32,
    pub max: usize,
    /// "dots" (soft glowing points), "sparks" (streaks that stretch with speed), "embers" (flickering, drifting),
    /// "streaklets" (fine light threads that trace the flow), "dust" (fine twinkling glitter),
    /// "stars" (four-point glints), "bubbles" (rising rings), "confetti" (tumbling paper),
    /// "ink" (dark drops, for light backgrounds), "pixels" (square glowing chips).
    pub style: String,
    /// "note" (note color), "fire" (white to orange to red), "white", "rainbow" (random hues),
    /// "palette" (random colors from colors.palette).
    pub color_mode: String,
    /// Streak length per unit of speed (sparks style).
    pub stretch: f32,
    /// Random twinkle (0 = steady, 1 = sparkly).
    pub twinkle: f32,
    /// Particles rise in curling twin streams, like flame tongues, 0..2.
    pub curl: f32,
    /// A smooth swirling current that carries particles into wisps and filaments, 0..2.
    pub flow: f32,
    /// Size of the swirls in the current, px.
    pub flow_scale: f32,
    /// color_mode = "fade": color when a particle is born and when it dies.
    pub start_color: String,
    pub end_color: String,
}
impl Default for ParticlesCfg {
    fn default() -> Self {
        Self {
            enabled: true,
            burst: 26,
            emit_rate: 35.0,
            speed: 260.0,
            speed_jitter: 0.6,
            spread_deg: 28.0,
            gravity: 320.0,
            drag: 1.2,
            turbulence: 40.0,
            lifetime: 1.1,
            size: 3.0,
            size_jitter: 0.6,
            brightness: 1.8,
            white_core: 0.4,
            max: 40000,
            style: "dots".into(),
            color_mode: "note".into(),
            stretch: 0.045,
            twinkle: 0.0,
            curl: 0.0,
            flow: 0.0,
            flow_scale: 160.0,
            start_color: "#ffe9ff".into(),
            end_color: "#3a0f80".into(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct RipplesCfg {
    pub enabled: bool,
    pub max_radius: f32,
    pub duration: f32,
    pub thickness: f32,
    pub intensity: f32,
}
impl Default for RipplesCfg {
    fn default() -> Self {
        Self { enabled: false, max_radius: 220.0, duration: 0.9, thickness: 3.0, intensity: 1.4 }
    }
}

/// GPU fluid simulation: colored smoke that rises from pressed keys and swirls.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SmokeCfg {
    pub enabled: bool,
    /// Brightness of the smoke.
    pub intensity: f32,
    /// How much smoke each key puts out.
    pub amount: f32,
    /// How fast it rises (px/s).
    pub speed: f32,
    /// Puff size, in key widths.
    pub size: f32,
    /// How long smoke lingers (s).
    pub linger: f32,
    /// Swirliness (vorticity).
    pub swirl: f32,
    /// Extra puff on each note-on, scaled by velocity.
    pub burst: f32,
    /// Simulation detail: 1 = quarter resolution (default), 2 = half (sharper, more GPU).
    pub quality: u32,
    /// Rising notes stir the smoke as they pass.
    pub notes_stir: bool,
    /// Volumetric lighting: smoke is lit from the keyboard and shadows itself, 0..1.
    pub shading: f32,
    /// "glow" (smoke gives off light) or "ink" (dark ink spreading through water, for light backgrounds).
    pub mode: String,
}
impl Default for SmokeCfg {
    fn default() -> Self {
        Self {
            enabled: false,
            intensity: 0.9,
            amount: 1.0,
            speed: 420.0,
            size: 1.6,
            linger: 2.2,
            swirl: 18.0,
            burst: 1.0,
            quality: 1,
            notes_stir: true,
            shading: 0.7,
            mode: "glow".into(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct BackgroundCfg {
    pub top: String,
    pub bottom: String,
    pub stars: u32,
    pub star_brightness: f32,
    pub star_twinkle: f32,
    /// Optional background picture (png/jpg/webp/bmp). Empty = gradient.
    pub image: String,
    /// Picture brightness, 0..1.
    pub image_brightness: f32,
    /// "gradient", "nebula" (drifting colored clouds), "aurora" (moving light curtains), "grid" (retro
    /// perspective grid and striped sun), "paper" (fibers and blotches; use light top/bottom colors),
    /// "warp" (hyperspace star streaks), "caustics" (underwater light).
    pub style: String,
    /// Accent color for nebula/aurora.
    pub accent: String,
    pub accent2: String,
    /// Brightness of the nebula/aurora.
    pub intensity: f32,
    /// How fast it drifts.
    pub motion: f32,
    /// How much it brightens while you play, 0..2.
    pub react: f32,
}
impl Default for BackgroundCfg {
    fn default() -> Self {
        Self {
            top: "#04050a".into(),
            bottom: "#0c0f1e".into(),
            stars: 0,
            star_brightness: 0.6,
            star_twinkle: 1.0,
            image: String::new(),
            image_brightness: 0.45,
            style: "gradient".into(),
            accent: "#3a1c8c".into(),
            accent2: "#0c6f8f".into(),
            intensity: 0.5,
            motion: 1.0,
            react: 0.6,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct BloomCfg {
    pub enabled: bool,
    pub threshold: f32,
    pub soft_knee: f32,
    pub intensity: f32,
    /// Glow size (1-8). Each step doubles how far the glow reaches.
    pub radius: u32,
    /// How much the wide glow contributes vs the tight one, 0..1.
    pub scatter: f32,
}
impl Default for BloomCfg {
    fn default() -> Self {
        Self { enabled: true, threshold: 0.85, soft_knee: 0.5, intensity: 0.9, radius: 6, scatter: 0.65 }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PostCfg {
    /// "aces", "reinhard", "none".
    pub tonemap: String,
    pub exposure: f32,
    pub vignette: f32,
    /// Horizontal lens streaks from bright lights (anamorphic flare), 0..2.
    pub streaks: f32,
    pub streak_tint: String,
    /// Color fringing toward the screen edges, 0..1.
    pub chromatic: f32,
    /// Film grain, 0..1.
    pub grain: f32,
    pub saturation: f32,
    pub contrast: f32,
    /// God rays: bright light streams outward from the keyboard, 0..2.
    pub light_shafts: f32,
    /// How far the rays reach, 0..1.
    pub shaft_length: f32,
    /// Soft bokeh smudges on the "lens" that light up in the glow, 0..2.
    pub lens_dirt: f32,
    /// CRT scanlines and RGB mask, 0..1.5.
    pub scanlines: f32,
    /// Chunky pixels: pixel size in screen pixels (0 or 1 = off).
    pub pixelate: f32,
    /// Limit each color channel to this many levels with ordered dithering (0 = off, e.g. 4-8 for retro).
    pub posterize: u32,
    /// Digital glitch bursts on loud hits, 0..2.
    pub glitch: f32,
    /// Two-color grading: 0 = off, 1 = fully mapped onto the dark/light colors.
    pub duotone: f32,
    pub duotone_dark: String,
    pub duotone_light: String,
}
impl Default for PostCfg {
    fn default() -> Self {
        Self {
            tonemap: "aces".into(),
            exposure: 1.0,
            vignette: 0.35,
            streaks: 0.0,
            streak_tint: "#8fb4ff".into(),
            chromatic: 0.0,
            grain: 0.0,
            saturation: 1.0,
            contrast: 1.0,
            light_shafts: 0.0,
            shaft_length: 0.55,
            lens_dirt: 0.0,
            scanlines: 0.0,
            pixelate: 0.0,
            posterize: 0,
            glitch: 0.0,
            duotone: 0.0,
            duotone_dark: "#0a0a12".into(),
            duotone_light: "#f4e6c8".into(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PlaybackCfg {
    pub speed: f64,
    /// Semitones the song is moved up (or down), -12..12.
    pub transpose: i32,
    /// Seconds of lead-in before the first note when a file starts.
    pub lead_in: f64,
    pub loop_playback: bool,
    /// Also draw the rising "live" bars for notes played by the file.
    pub rising_notes_from_file: bool,
}
impl Default for PlaybackCfg {
    fn default() -> Self {
        Self { speed: 1.0, transpose: 0, lead_in: 3.0, loop_playback: false, rising_notes_from_file: false }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct RecordingCfg {
    pub folder: String,
}
impl Default for RecordingCfg {
    fn default() -> Self {
        Self { folder: "recordings".into() }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct UpdatesCfg {
    /// Look for a new version when the app starts (at most once a day).
    pub check_automatically: bool,
    /// Unix time of the last check.
    pub last_check: u64,
    /// A version the user chose to skip.
    pub skip_version: String,
}
impl Default for UpdatesCfg {
    fn default() -> Self {
        Self { check_automatically: true, last_check: 0, skip_version: String::new() }
    }
}

// ---------------------------------------------------------------------------------------------
// Loading, presets, hot reload

pub const CONFIG_VERSION: u32 = 10;
/// Sections a preset never touches.
const KEEP_SECTIONS: &[&str] = &["version", "audio", "midi", "display", "layout", "labels", "learn", "export", "clips", "metronome", "playback", "recording", "updates", "library", "together", "theory", "drills", "reflex", "flow", "daily", "pedal", "tutorial"];
pub const DEFAULT_CONFIG: &str = include_str!("../config.toml");
pub const DEFAULT_PRESETS: &[(&str, &str)] = &[
    ("1-violet-embers.toml", include_str!("../presets/1-violet-embers.toml")),
    ("2-neon-glow.toml", include_str!("../presets/2-neon-glow.toml")),
    ("3-gold-dust.toml", include_str!("../presets/3-gold-dust.toml")),
    ("4-rainbow-galaxy.toml", include_str!("../presets/4-rainbow-galaxy.toml")),
    ("5-solar-glow.toml", include_str!("../presets/5-solar-glow.toml")),
    ("6-aurora-glass.toml", include_str!("../presets/6-aurora-glass.toml")),
    ("7-gem-galaxy.toml", include_str!("../presets/7-gem-galaxy.toml")),
    ("8-crystal-cathedral.toml", include_str!("../presets/8-crystal-cathedral.toml")),
    ("9-frozen.toml", include_str!("../presets/9-frozen.toml")),
    ("10-emerald-glow.toml", include_str!("../presets/10-emerald-glow.toml")),
    ("11-rose-embers.toml", include_str!("../presets/11-rose-embers.toml")),
    ("12-midnight-cover.toml", include_str!("../presets/12-midnight-cover.toml")),
    ("13-arcade.toml", include_str!("../presets/13-arcade.toml")),
];

/// Built-in presets from earlier versions that are no longer shipped (or were renumbered).
/// If one of these is still on disk unedited, it is removed.
const RETIRED_PRESETS: &[&str] = &[
    "1-classic.toml", "2-neon.toml", "3-fireworks.toml", "4-ripples.toml", "5-rainbow-galaxy.toml",
    "6-minimal.toml", "7-cinematic-smoke.toml", "8-aurora-glass.toml", "9-fire.toml", "10-gem-galaxy.toml",
    "11-crystal-cathedral.toml", "12-molten-core.toml", "13-frozen.toml", "14-stardust.toml",
    "15-synthwave.toml", "16-sumi-ink.toml", "17-arcade.toml", "18-hyperspace.toml", "19-deep-sea.toml",
    "20-noir.toml", "21-confetti-day.toml", "22-glitch.toml", "23-lesson.toml", "24-midnight-cover.toml",
    "25-particle-storm.toml", "26-black-midi.toml", "27-led-rig.toml", "28-lofi-dusk.toml",
    "29-violet-embers.toml",
    "2-rainbow-galaxy.toml", "3-aurora-glass.toml", "4-gem-galaxy.toml", "5-crystal-cathedral.toml", "6-frozen.toml", "7-stardust.toml", "8-fire.toml", "9-ripples.toml", "10-arcade.toml", "11-midnight-cover.toml", "12-particle-storm.toml", "13-rose-embers.toml", "14-tide-glow.toml", "15-starlight.toml",
];

/// FNV-1a hashes of earlier versions of the built-in presets. A preset file that still matches one of
/// these was never edited by the user, so it is safe to replace with the current version.
const OLD_PRESET_HASHES: &[u64] = &[
    0x57ab05571984268c, // 10-gem-galaxy v1
    0x20c5347ca974c4dd, // 7-cinematic-smoke v1
    0x69f1e422ad3d1024, // 8-aurora-glass v1
    0x55963387b5dded4d, // 9-fire v1
    // v2/v3 (before the clean-look rework)
    0x1ea6edf50367cecb, // 1-classic
    0x207160c61c5b6616, // 2-neon
    0x804e66eeae68885c, // 3-fireworks
    0x0523992481f03f04, // 4-ripples
    0x8d7b2e16debdf2d6, // 5-rainbow-galaxy
    0xbfb68c9a14fb4b77, // 7-cinematic-smoke
    0xd6fb731a2c7c6514, // 8-aurora-glass
    0x25bebde73fbdafa0, // 9-fire
    0x78fe3d659275b8e7, // 10-gem-galaxy
    0xd54dffee451f400f, // 11-crystal-cathedral
    0x88c14b6b0b01d123, // 12-molten-core
    0x1cb8e2eba32368ea, // 13-frozen
    0xfb72742e0d336a80, // 14-stardust
    0x92cf0821ddbcf81b, // 15-synthwave
    0x38ca80fe2abb558f, // 16-sumi-ink
    0x1886aa6f1405d2fa, // 17-arcade
    0xd71bc9bdd4d025fa, // 18-hyperspace
    0xf1427813a3a12301, // 19-deep-sea
    0x0d1ab0adf189c0c4, // 20-noir
    0x2f992d6c19aabfdd, // 21-confetti-day
    0xea9cb25d639deba7, // 22-glitch
    // clean-look rework, first versions
    0x7cc345d9d6c4195c, // 10-gem-galaxy @8a9975f
    0x932a88f95f92f5f9, // 14-stardust @8a9975f
    0x200a8ad0a517ec70, // 17-arcade @8a9975f
    0xad65ff6bc7dc6219, // 21-confetti-day @8a9975f
    0x274dddf1e4554397, // 22-glitch @8a9975f
    0xf8bf891f158727b4, // 3-fireworks @8a9975f
    0x88cb9a34118b4c30, // 4-ripples @8a9975f
    0xc99045369144d760, // 5-rainbow-galaxy @8a9975f
    0x9819607347178bf4, // 7-cinematic-smoke @8a9975f
    0xaa417fe9aa5e265f, // 25-particle-storm @e0c828e
    0x24359c70b32b2099, // 26-black-midi @e0c828e
    0xa85ef9d69da07704, // 27-led-rig @e0c828e
    0x49b22f709f52b22d, // 1-classic @d2a22cb
    0x8c01789f1be50aed, // 10-gem-galaxy @d2a22cb
    0x32f21062c33ec120, // 11-crystal-cathedral @d2a22cb
    0xf7f957f52d57da8f, // 12-molten-core @d2a22cb
    0x287324551fb42e54, // 13-frozen @d2a22cb
    0xd922223ce3a49e9d, // 14-stardust @d2a22cb
    0x48812246bcb2bac0, // 15-synthwave @d2a22cb
    0x9ee9fa5de1ba9e59, // 16-sumi-ink @d2a22cb
    0x3b9dc01c4bdeeeb8, // 17-arcade @d2a22cb
    0xc6fa6007af821313, // 18-hyperspace @d2a22cb
    0x0bbaed5e3c0797ef, // 19-deep-sea @d2a22cb
    0xac3fb5c329fc9132, // 2-neon @d2a22cb
    0xe60ce5b27b37622a, // 20-noir @d2a22cb
    0x2669b3f58ac9643d, // 21-confetti-day @d2a22cb
    0x4d1331ce8560a338, // 22-glitch @d2a22cb
    0xe868943ab61b62fe, // 23-lesson @d2a22cb
    0xfde78af08222a085, // 24-midnight-cover @d2a22cb
    0x002a3598d4e5fd7b, // 25-particle-storm @d2a22cb
    0x6b68a3dd5d07ab52, // 26-black-midi @d2a22cb
    0x01a2fda0bdc65951, // 27-led-rig @d2a22cb
    0xfb10766352863f9f, // 28-lofi-dusk @d2a22cb
    0xa5c3ca277125607a, // 3-fireworks @d2a22cb
    0x5242795d4403148f, // 4-ripples @d2a22cb
    0x2beb33af8c887475, // 5-rainbow-galaxy @d2a22cb
    0x37bb73cf8cd6bb56, // 6-minimal @d2a22cb
    0x19d8bcb6db442213, // 7-cinematic-smoke @d2a22cb
    0x81e51b35f3b75f92, // 8-aurora-glass @d2a22cb
    0xf6b59a0b93271a2d, // 9-fire @d2a22cb
    0xc0fb43e77964f4bb, // 10-gem-galaxy @236f1fe
    0x3bb597db40119b07, // 14-stardust @236f1fe
    0x6c5a28356655f3f1, // 17-arcade @236f1fe
    0xa46a866fc31132ea, // 18-hyperspace @236f1fe
    0x5472a17fcaa6bf72, // 23-lesson @236f1fe
    0x0a80fc10bbabdb8d, // 28-lofi-dusk @236f1fe
    0x0a580a7e5d433013, // 29-violet-embers @236f1fe
    0x3fdf3c07b0c57257, // 3-fireworks @236f1fe
    0x10033e6cc98221eb, // 5-rainbow-galaxy @236f1fe
    0xadfa44f8fff22792, // 7-cinematic-smoke @236f1fe
    0x1a81f57464271ac1, // 6-minimal @a4bb2bd
    0x583d11ecccf6739a, // 2-rainbow-galaxy @1.4.1
    0x45f2640dc67b592f, // 3-aurora-glass @1.4.1
    0x44e8eb6f68bbfadb, // 4-gem-galaxy @1.4.1
    0x0a3294789007bb0a, // 5-crystal-cathedral @1.4.1
    0xaaae49d3e192ed43, // 6-frozen @1.4.1
    0x0304947374478017, // 7-stardust @1.4.1
    0x69be2d4d817f5e64, // 8-fire @1.4.1
    0x97ea2572b372f339, // 9-ripples @1.4.1
    0x26d5851efb22bb12, // 10-arcade @1.4.1
    0x34e4c602d1291103, // 11-midnight-cover @1.4.1
    0x9bff2edb14192691, // 12-particle-storm @1.4.1
    0x2f0a93c2b8ceafc2, // 13-rose-embers @1.4.1
    0x97356f68469568c6, // 14-tide-glow @1.4.1
    0xa6967eed0a85f8a9, // 15-starlight @1.4.1
];

pub fn preset_hash(text: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in text.replace('\r', "").trim().bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

pub struct SettingsManager {
    pub base_dir: PathBuf,
    pub config_path: PathBuf,
    pub presets_dir: PathBuf,
    pub preset_files: Vec<PathBuf>,
    /// config.toml didn't exist yet (a new install)
    pub created_config: bool,
    pub active_preset: Option<usize>,
    last_mtime: Option<SystemTime>,
    last_check: std::time::Instant,
}

impl SettingsManager {
    pub fn new() -> Self {
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| cwd.clone());
        // Prefer the working directory if it already holds a config (e.g. `cargo run`), else the exe folder.
        let base_dir = if cwd.join("config.toml").exists() { cwd } else { exe_dir };
        let config_path = base_dir.join("config.toml");
        let presets_dir = base_dir.join("presets");
        let created_config = !config_path.exists();
        if created_config {
            let _ = std::fs::write(&config_path, DEFAULT_CONFIG);
        }
        // Install any built-in preset that isn't there yet (new versions add presets).
        let _ = std::fs::create_dir_all(&presets_dir);
        // Retired built-in presets the user never edited are removed.
        for name in RETIRED_PRESETS {
            let f = presets_dir.join(name);
            if DEFAULT_PRESETS.iter().any(|(n, _)| n == name) {
                continue;
            }
            if std::fs::read_to_string(&f).is_ok_and(|old| OLD_PRESET_HASHES.contains(&preset_hash(&old))) {
                let _ = std::fs::remove_file(&f);
            }
        }
        // Built-in presets the user never edited are refreshed to the current version.
        for (name, body) in DEFAULT_PRESETS {
            let f = presets_dir.join(name);
            let stale = std::fs::read_to_string(&f)
                .map(|old| OLD_PRESET_HASHES.contains(&preset_hash(&old)) && preset_hash(&old) != preset_hash(body))
                .unwrap_or(true);
            if stale {
                let _ = std::fs::write(f, body);
            }
        }
        let mut m = Self {
            base_dir,
            config_path,
            presets_dir,
            preset_files: vec![],
            created_config,
            active_preset: None,
            last_mtime: None,
            last_check: std::time::Instant::now(),
        };
        m.scan_presets();
        m
    }

    pub fn scan_presets(&mut self) {
        let mut files: Vec<PathBuf> = std::fs::read_dir(&self.presets_dir)
            .map(|rd| {
                rd.filter_map(|e| e.ok().map(|e| e.path()))
                    .filter(|p| p.extension().map(|e| e == "toml").unwrap_or(false))
                    .collect()
            })
            .unwrap_or_default();
        // natural order: 2-x before 10-x
        files.sort_by_key(|p| {
            let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let num: String = stem.chars().take_while(|c| c.is_ascii_digit()).collect();
            (num.parse::<u32>().unwrap_or(u32::MAX), stem.to_lowercase())
        });
        self.preset_files = files;
    }

    pub fn preset_name(&self) -> String {
        match self.active_preset.and_then(|i| self.preset_files.get(i)) {
            Some(p) => p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
            None => "config".into(),
        }
    }

    /// Load config.toml merged with the active preset. Errors are returned as text.
    pub fn load(&mut self) -> Result<Settings, String> {
        self.last_mtime = mtime(&self.config_path);
        let base_src = std::fs::read_to_string(&self.config_path).unwrap_or_default();
        let mut table: toml::Table =
            toml::from_str(&base_src).map_err(|e| format!("config.toml: {e}"))?;
        if let Some(p) = self.active_preset.and_then(|i| self.preset_files.get(i)) {
            let src = std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?;
            let mut over: toml::Table =
                toml::from_str(&src).map_err(|e| format!("{}: {e}", p.display()))?;
            // looks saved by earlier versions carry these along
            for k in ["together", "drills", "tutorial"] {
                over.remove(k);
            }
            // A preset is a complete look: start from the built-in look, not from whatever the last
            // preset left in config.toml, so nothing (sky, smoke, note style...) lingers between presets.
            // Devices, sound, display, playback and recording stay as they are.
            let mut look = toml::Table::try_from(Settings::default()).map_err(|e| e.to_string())?;
            for k in KEEP_SECTIONS {
                match table.get(*k) {
                    Some(v) => {
                        look.insert(k.to_string(), v.clone());
                    }
                    None => {
                        look.remove(*k);
                    }
                }
            }
            table = look;
            merge(&mut table, over);
        }
        let mut s = toml::Value::Table(table)
            .try_into::<Settings>()
            .map_err(|e| format!("settings: {e}"))?;
        if s.version < 5 && s.display.present_mode == "immediate" {
            // v5: immediate present tears on real monitors; mailbox is nearly as fast without tearing.
            s.display.present_mode = "mailbox".into();
        }
        if s.version < 4 {
            // v4: reverb level/decay and treble measured against SeeMusic (same soundfont, same notes).
            // Older reverb/EQ values don't carry over.
            let d = AudioCfg::default();
            s.audio.reverb = d.reverb;
            s.audio.volume = d.volume;
            s.audio.eq_low_db = d.eq_low_db;
            s.audio.eq_high_db = d.eq_high_db;
            s.audio.gain_db = d.gain_db;
        }
        if s.version < 6 {
            // v6: gentler velocity curve (matches SeeMusic: soft notes use the warmer samples),
            // narrower stereo, and a lower boost so overall loudness stays about the same.
            let d = AudioCfg::default();
            s.audio.gain_db = d.gain_db;
            s.audio.dynamics = d.dynamics;
            s.audio.stereo_width = d.stereo_width;
        }
        if s.version < 7 {
            // v7: re-fitted note for note against SeeMusic playing the same MIDI file
            // (level, treble, stereo width, release length, reverb amount).
            let d = AudioCfg::default();
            s.audio.gain_db = d.gain_db;
            s.audio.eq_high_db = d.eq_high_db;
            s.audio.eq_low_db = d.eq_low_db;
            s.audio.stereo_width = d.stereo_width;
            s.audio.release_scale = d.release_scale;
            s.audio.reverb = d.reverb;
        }
        if s.version < 8 {
            // v8: the keyboard's flat red strip became a thin glowing light line over dark felt
            let d = KeysCfg::default();
            if s.keys.edge_line_color.eq_ignore_ascii_case("#8a1c2b") {
                s.keys.edge_line_color = d.edge_line_color;
            }
            if s.keys.felt_color.eq_ignore_ascii_case("#5c0f1a") {
                s.keys.felt_color = d.felt_color;
            }
        }
        if s.version < 10 {
            // v10: ready for everyone: stats off unless asked for, the computer keyboard plays notes
            // (the letter shortcuts are gone), and the welcome card shows once
            s.display.show_stats_in_title = false;
            s.midi.computer_keyboard = true;
        }
        if s.version < 9 {
            // v9: the flat studio keyboard with gradient-lit keys is the standard look; no octave lines
            s.layout.octave_lines = false;
            let d = KeysCfg::default();
            s.keys.look = d.look;
            s.keys.white_color = d.white_color;
            s.keys.black_color = d.black_color;
            s.keys.felt = d.felt;
            s.keys.edge_line = d.edge_line;
            s.keys.press_colors = d.press_colors;
        }
        s.version = CONFIG_VERSION;
        Ok(s)
    }

    /// Returns true (at most every 250 ms) when config.toml changed on disk.
    pub fn changed(&mut self) -> bool {
        if self.last_check.elapsed().as_millis() < 250 {
            return false;
        }
        self.last_check = std::time::Instant::now();
        let m = mtime(&self.config_path);
        m.is_some() && m != self.last_mtime
    }

    /// Write the full current settings to config.toml (used for auto-save).
    pub fn save_config(&mut self, s: &Settings) -> Result<(), String> {
        let mut s = s.clone();
        s.version = CONFIG_VERSION;
        let body = toml::to_string_pretty(&s).map_err(|e| e.to_string())?;
        let header = "# Keyfall settings. Saved automatically by the in-app menu (Tab).\n\
                      # You can still edit this file by hand; changes apply when you save it.\n\n";
        std::fs::write(&self.config_path, format!("{header}{body}")).map_err(|e| e.to_string())?;
        self.last_mtime = mtime(&self.config_path);
        Ok(())
    }

    /// Save the current *look* (no device/audio/playback settings) as a preset.
    pub fn save_preset(&mut self, s: &Settings, name: &str) -> Result<PathBuf, String> {
        let mut table: toml::Table = toml::Table::try_from(s).map_err(|e| e.to_string())?;
        for k in KEEP_SECTIONS.iter().copied().filter(|k| *k != "version") {
            table.remove(k);
        }
        let body = toml::to_string_pretty(&table).map_err(|e| e.to_string())?;
        let clean: String = name
            .chars()
            .map(|c| if c.is_alphanumeric() || c == '-' || c == ' ' { c } else { '_' })
            .collect();
        let clean = clean.trim();
        let path = if clean.is_empty() {
            let mut n = 1;
            loop {
                let p = self.presets_dir.join(format!("9-custom-{n}.toml"));
                if !p.exists() {
                    break p;
                }
                n += 1;
            }
        } else {
            self.presets_dir.join(format!("{clean}.toml"))
        };
        std::fs::write(&path, body).map_err(|e| e.to_string())?;
        self.scan_presets();
        self.active_preset = self.preset_files.iter().position(|p| *p == path);
        Ok(path)
    }

    pub fn preset_names(&self) -> Vec<String> {
        self.preset_files
            .iter()
            .map(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default())
            .collect()
    }
}

fn mtime(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// A look file on its own (over the built-in defaults), for its preview picture.
pub fn preset_look(path: &Path) -> Result<Settings, String> {
    let src = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let over: toml::Table = toml::from_str(&src).map_err(|e| e.to_string())?;
    let mut table = toml::Table::try_from(Settings::default()).map_err(|e| e.to_string())?;
    merge(&mut table, over);
    toml::Value::Table(table).try_into::<Settings>().map_err(|e| e.to_string())
}

fn merge(base: &mut toml::Table, over: toml::Table) {
    for (k, v) in over {
        match (base.get_mut(&k), v) {
            (Some(toml::Value::Table(b)), toml::Value::Table(o)) => merge(b, o),
            (_, v) => {
                base.insert(k, v);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A new section is part of a look or it isn't: picking a look must not reset the rest.
    #[test]
    fn looks_only_hold_looks() {
        const LOOK: &[&str] = &["notes", "colors", "keys", "particles", "ripples", "smoke", "background", "bloom", "post"];
        for k in toml::Table::try_from(Settings::default()).unwrap().keys() {
            assert!(LOOK.contains(&k.as_str()) != KEEP_SECTIONS.contains(&k.as_str()), "{k}");
        }
    }

    /// Regenerates config.toml from the built-in defaults: `cargo test write_default_config -- --ignored`
    #[test]
    #[ignore]
    fn write_default_config() {
        let mut s = Settings::default();
        s.version = CONFIG_VERSION;
        let body = toml::to_string_pretty(&s).unwrap();
        let header = "# Keyfall settings. Easiest way to change them: press Tab in the app.\n\
                      # You can also edit this file; changes apply as soon as you save it.\n\n";
        std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/config.toml"), format!("{header}{body}")).unwrap();
    }

    #[test]
    fn preset_hash_matches_tooling() {
        assert_eq!(preset_hash("a\r\nb\n"), preset_hash("a\nb"));
    }

    #[test]
    fn presets_parse() {
        for (name, body) in DEFAULT_PRESETS {
            let mut t: toml::Table = toml::from_str(DEFAULT_CONFIG).unwrap();
            merge(&mut t, toml::from_str(body).unwrap());
            toml::Value::Table(t).try_into::<Settings>().unwrap_or_else(|e| panic!("{name}: {e}"));
        }
    }

    #[test]
    fn presets_dont_linger() {
        let dir = std::env::temp_dir().join(format!("pv-preset-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("presets")).unwrap();
        for (name, body) in DEFAULT_PRESETS {
            std::fs::write(dir.join("presets").join(name), body).unwrap();
        }
        // a config.toml polluted by an earlier preset (as auto-save used to leave it)
        let mut polluted = Settings::default();
        polluted.background.style = "aurora".into();
        polluted.smoke.enabled = true;
        polluted.notes.texture = "frost".into();
        polluted.layout.first_key = 36;
        std::fs::write(dir.join("config.toml"), toml::to_string(&polluted).unwrap()).unwrap();
        let mut m = SettingsManager {
            base_dir: dir.clone(),
            config_path: dir.join("config.toml"),
            presets_dir: dir.join("presets"),
            preset_files: vec![],
            created_config: false,
            active_preset: None,
            last_mtime: None,
            last_check: std::time::Instant::now(),
        };
        m.scan_presets();
        let i = m.preset_files.iter().position(|p| p.ends_with("10-emerald-glow.toml")).unwrap();
        m.active_preset = Some(i);
        let s = m.load().unwrap();
        assert_eq!(s.background.style, "gradient");
        assert!(!s.smoke.enabled);
        assert_eq!(s.notes.style, "neon");
        assert_eq!(s.layout.first_key, 36, "keyboard range is kept");
        assert_eq!(s.colors.palette[0], "#19ffa0", "preset applied");
        // natural order: 10 comes after 9, 13 is last
        let names: Vec<String> = m.preset_files.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names[9], "10-emerald-glow.toml");
        assert_eq!(names.last().unwrap(), "13-arcade.toml");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
