//! "Make a Short": from a song file to a vertical video ready for YouTube Shorts. The song is
//! played with expression (perform.rs) by a pair of hands (hands.rs), in the current look.

use crate::export::ExportJob;
use crate::fingering::is_black;
use crate::gfx::Gfx;
use crate::hands::{Rig, KEY_MM};
use crate::perform::{self, Options};
use crate::scene::{hex, HandsOn};
use crate::settings::Settings;
use crate::song::Song;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const W: u32 = 1080;
pub const H: u32 = 1920;
/// A Short over a minute with a copyright claim is blocked everywhere, so videos stay under it.
pub const LONGEST: f64 = 59.0;
/// Video before the first note and after the last one.
const LEAD: f64 = 1.0;
const TAIL: f64 = 2.4;

/// Skin tones to pick from.
pub const SKINS: [(&str, &str); 5] = [("Light", "#e6b79a"), ("Fair", "#d9a07c"), ("Tan", "#bd8159"), ("Brown", "#8f5a3a"), ("Dark", "#5c3826")];

/// Everything a Short needs before it's rendered.
pub struct Short {
    pub song: Song,
    pub settings: Settings,
    pub hands: Option<HandsOn>,
    pub title: Option<(String, String, f64, f64)>,
}

/// Work out the performance, the hands and the framing. `here` is where the song is now, for
/// starting at the current spot.
pub fn prepare(s: &Settings, song: &Song, here: f64) -> Result<Short, String> {
    let c = &s.short;
    let upper = crate::learn::auto_upper(song);
    let longest = (c.seconds as f64).clamp(10.0, LONGEST);
    let mut opt = Options {
        expression: c.expression,
        max_secs: longest - LEAD - TAIL,
        from: match c.start.as_str() {
            "beginning" => Some(0.0),
            "here" => Some(here.max(0.0)),
            _ => None,
        },
    };
    let mut p = perform::perform(song, &upper, &opt)?;
    // slowing down at the end can push it past the limit
    for _ in 0..4 {
        let over = p.duration + LEAD + TAIL - longest;
        if over <= 0.0 {
            break;
        }
        opt.max_secs = (opt.max_secs - over - 0.5).max(5.0);
        p = perform::perform(song, &upper, &opt)?;
    }

    let mut o = s.clone();
    // the keys in use fill the width
    let lo = p.notes.iter().map(|n| n.pitch).min().unwrap_or(48);
    let hi = p.notes.iter().map(|n| n.pitch).max().unwrap_or(72);
    let (first, last) = key_range(lo, hi);
    o.layout.first_key = first;
    o.layout.last_key = last;
    o.layout.show_keyboard = true;
    o.layout.keyboard_position = "bottom".into();
    o.layout.key_length = 150.0 / KEY_MM;
    let whites = (first..=last).filter(|&k| !is_black(k)).count() as f32;
    let ppm = W as f32 / whites / KEY_MM;
    // room for the hands, and for YouTube's own title and buttons at the bottom
    o.layout.front = if c.hands == "off" { 0.2 } else { (225.0 * ppm / H as f32).clamp(0.2, 0.3) };
    let area = H as f32 * (1.0 - o.layout.front) - 150.0 * ppm;
    o.notes.speed = area / 2.5;
    o.playback.speed = 1.0;
    o.playback.rising_notes_from_file = false;
    o.export.width = W;
    o.export.height = H;
    o.export.fps = c.fps.clamp(24, 60);
    o.export.lead_in = LEAD;
    o.export.tail = TAIL;
    // two colors means one per hand: by who plays the note, not by where it is
    if o.colors.scheme.eq_ignore_ascii_case("hands") {
        o.colors.channel_palette = vec![o.colors.right_hand.clone(), o.colors.left_hand.clone()];
        o.colors.scheme = "channel".into();
    }
    // a clean picture: no practice helpers
    o.labels.chords = false;
    o.labels.fingers = c.finger_numbers;
    o.labels.on_notes = false;
    o.labels.on_keys = "off".into();
    o.labels.pedal = false;
    o.learn.mode = "off".into();
    o.learn.sheet_music = false;
    o.metronome.visual = false;
    o.audio.half_pedal = false;
    // the video is levelled as a whole at the end; nothing squeezes the phrasing on the way
    o.audio.limiter = false;
    o.audio.gain_db = o.audio.gain_db.min(0.0) - 4.0;
    // wide enough between soft and loud for the tune to stand clear of its chords
    o.audio.dynamics = o.audio.dynamics.max(1.75);

    let hands = (c.hands != "off").then(|| {
        let centre = p.notes.iter().map(|n| n.pitch as f32).sum::<f32>() / p.notes.len() as f32;
        let rig = Rig::new(&p, first, centre.clamp(56.0, 68.0));
        crate::log!("Hands: farthest fingertip from its key {:.1} mm, longest stretch {:.2}x", rig.miss, rig.strain);
        HandsOn { rig, lead: LEAD, ghost: c.hands == "clear", skin: hex(&c.skin), sleeve: hex(&c.sleeve) }
    });
    let name = Path::new(&song.name).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let title = c.title.then(|| {
        let (a, b) = title_lines(&name);
        (a, b, 0.0, LEAD + 3.6)
    });
    let r = &p.report;
    crate::log!(
        "Performance: {} notes ({} left out), {} phrases, tune {:.0} over {:.0}, pedal down {:.0}% of the time, {:.0} changes a minute",
        r.notes, r.dropped, r.phrases, r.melody_vel, r.other_vel, r.pedal_share * 100.0, r.pedal_changes
    );
    Ok(Short { song: p.song(&name), settings: o, hands, title })
}

/// At least three octaves of keys around the notes, starting and ending on a white key.
fn key_range(lo: u8, hi: u8) -> (u8, u8) {
    let (mut a, mut b) = (lo.saturating_sub(2).max(21), (hi + 2).min(108));
    while b - a < 38 {
        if a > 21 {
            a -= 1;
        }
        if b < 108 {
            b += 1;
        }
    }
    while is_black(a) {
        a -= 1;
    }
    while is_black(b) {
        b += 1;
    }
    (a, b)
}

/// "Sparkle (Your Name).mid" -> "Sparkle", "Your Name"
fn title_lines(name: &str) -> (String, String) {
    let t = name.trim_end_matches(".mid").trim_end_matches(".midi").trim();
    match t.split_once('(') {
        Some((a, b)) if !a.trim().is_empty() => (a.trim().into(), b.trim_end_matches(')').trim().into()),
        _ => match t.split_once(" - ") {
            Some((a, b)) => (a.trim().into(), b.trim().into()),
            None => (t.into(), String::new()),
        },
    }
}

impl Short {
    pub fn start(self, gfx: &Gfx, font: Option<Arc<rustysynth::SoundFont>>, base: &Path, ffmpeg: PathBuf, stills: &[f64]) -> Result<ExportJob, String> {
        let mut job = ExportJob::start(gfx, &self.settings, self.song, font, base, ffmpeg)?;
        job.dress(self.settings, self.hands, self.title, stills);
        Ok(job)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_under_a_minute() {
        let song = Song::load(Path::new("assets/songs/5-fur-elise.mid")).unwrap();
        let mut s = Settings::default();
        for secs in [15.0, 30.0, 59.0] {
            s.short.seconds = secs;
            let p = prepare(&s, &song, 0.0).unwrap();
            assert!(p.song.duration + LEAD + TAIL <= secs as f64 + 0.01, "{}", p.song.duration);
            assert!(p.song.notes.iter().all(|n| (p.settings.layout.first_key..=p.settings.layout.last_key).contains(&n.pitch)));
        }
    }

    #[test]
    fn splits_the_title() {
        assert_eq!(title_lines("Sparkle (Your Name).mid"), ("Sparkle".into(), "Your Name".into()));
        assert_eq!(title_lines("Lemon"), ("Lemon".into(), String::new()));
    }

    /// How much louds and softs differ in the finished sound: PV_SF2=font PV_MIDI=folder.
    #[test]
    #[ignore]
    fn loud_and_soft() {
        let (Ok(font), Ok(dir)) = (std::env::var("PV_SF2"), std::env::var("PV_MIDI")) else { return };
        let font = Arc::new(rustysynth::SoundFont::new(&mut std::fs::File::open(font).unwrap()).unwrap());
        for f in crate::library::songs_in(Path::new(&dir)) {
            let Ok(song) = Song::load(&f) else { continue };
            let Ok(p) = prepare(&Settings::default(), &song, 0.0) else { continue };
            let ev: Vec<(f64, [u8; 3])> = p.song.events.iter().map(|e| (e.t, e.bytes)).collect();
            let mut pcm = crate::audio::render_offline(&font, &p.settings.audio, &ev, p.song.duration, &|_| {}).unwrap();
            let raw = pcm.iter().map(|x| x.unsigned_abs()).max().unwrap_or(0) as f32 / 32768.0;
            crate::audio::level(&mut pcm);
            let mut db: Vec<f64> = pcm
                .chunks(48000 * 4)
                .map(|c| 10.0 * (c.iter().map(|&x| (x as f64 / 32768.0).powi(2)).sum::<f64>() / c.len() as f64).max(1e-9).log10())
                .collect();
            db.sort_by(f64::total_cmp);
            let at = |q: f64| db[((db.len() - 1) as f64 * q) as usize];
            println!("{:40.40} peak before {raw:.2}, 2 s loudness {:.1} .. {:.1} .. {:.1} dB", f.file_stem().unwrap().to_string_lossy(), at(0.1), at(0.5), at(0.95));
            assert!(raw < 0.99, "clipped");
        }
    }
}
