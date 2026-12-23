//! The song library: a few free songs that come with the app, the songs folder next to it, any
//! folders you add, and the songs you opened recently.

use std::path::{Path, PathBuf};

/// Public domain melodies in easy two-hand arrangements, as MusicXML with fingering (made by
/// tools/gen_songs.py).
pub const FREE_SONGS: &[(&str, &str, &[u8])] = &[
    ("1-twinkle-twinkle.musicxml", "Twinkle, Twinkle, Little Star", include_bytes!("../assets/songs/1-twinkle-twinkle.musicxml")),
    ("2-ode-to-joy.musicxml", "Ode to Joy (Beethoven)", include_bytes!("../assets/songs/2-ode-to-joy.musicxml")),
    ("3-happy-birthday.musicxml", "Happy Birthday", include_bytes!("../assets/songs/3-happy-birthday.musicxml")),
    ("4-jingle-bells.musicxml", "Jingle Bells", include_bytes!("../assets/songs/4-jingle-bells.musicxml")),
    ("5-fur-elise.musicxml", "F\u{fc}r Elise, opening (Beethoven)", include_bytes!("../assets/songs/5-fur-elise.musicxml")),
];

pub const FREE_FOLDER: &str = "Free songs";

pub fn songs_dir(base: &Path) -> PathBuf {
    base.join("songs")
}

/// Put the free songs in songs/Free songs (missing ones only, so your own edits stay).
pub fn install_free_songs(base: &Path) {
    let dir = songs_dir(base).join(FREE_FOLDER);
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    for (name, _, data) in FREE_SONGS {
        let p = dir.join(name);
        if !p.exists() {
            let _ = std::fs::write(&p, data);
        }
        // 1.1 put MIDI versions here; the MusicXML ones replace them
        let old = p.with_extension("mid");
        if old.exists() {
            let _ = std::fs::remove_file(old);
        }
    }
}

/// The title of one of the free songs.
pub fn free_title(p: &Path) -> Option<&'static str> {
    if !p.parent().and_then(|d| d.file_name()).is_some_and(|d| d == FREE_FOLDER) {
        return None;
    }
    FREE_SONGS.iter().find(|f| p.file_name().is_some_and(|n| n.to_string_lossy() == f.0)).map(|f| f.1)
}

/// A song file, or the songs in a folder.
pub fn songs_in(p: &Path) -> Vec<PathBuf> {
    if !p.is_dir() {
        return vec![p.to_path_buf()];
    }
    let mut v: Vec<PathBuf> = std::fs::read_dir(p).map(|rd| rd.flatten().map(|e| e.path()).filter(|p| is_song(p)).collect()).unwrap_or_default();
    v.sort();
    v
}

pub fn is_song(p: &Path) -> bool {
    p.extension().is_some_and(|e| {
        let e = e.to_string_lossy().to_lowercase();
        matches!(e.as_str(), "mid" | "midi" | "kar" | "musicxml" | "mxl")
    })
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub path: PathBuf,
    pub title: String,
    /// "Free songs", "Your songs" or the added folder's name
    pub group: String,
    /// lower-case title + folder, for searching
    key: String,
}

impl Entry {
    pub fn matches(&self, q: &str) -> bool {
        q.split_whitespace().all(|w| self.key.contains(&w.to_lowercase()))
    }
}

/// A readable title from a file name: "05_fur-elise.mid" -> "Fur Elise".
pub fn title(p: &Path) -> String {
    if let Some(t) = free_title(p) {
        return t.to_string();
    }
    let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let t = stem.trim_start_matches(|c: char| c.is_ascii_digit()).trim_start_matches(['-', '_', ' ', '.']);
    let t = if t.trim().is_empty() { stem.as_str() } else { t };
    // a name already written with spaces ("Married Life (Up)") is kept as it is
    if t.contains(' ') && t.chars().any(|c| c.is_uppercase()) {
        return t.trim().to_string();
    }
    let words: Vec<String> = t.split(['-', '_', ' ']).filter(|w| !w.is_empty()).map(String::from).collect();
    let all_lower = !t.chars().any(|c| c.is_uppercase());
    words
        .into_iter()
        .enumerate()
        .map(|(i, w)| {
            const SMALL: &[&str] = &["a", "an", "and", "the", "of", "to", "in", "on", "for", "or", "at", "by"];
            if all_lower && i > 0 && SMALL.contains(&w.as_str()) {
                w
            } else if all_lower {
                let mut c = w.chars();
                c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
            } else {
                w
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn walk(dir: &Path, depth: u32, group: &str, out: &mut Vec<Entry>, skip: Option<&Path>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut items: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    items.sort();
    for p in items {
        if Some(p.as_path()) == skip {
            continue;
        }
        if p.is_dir() {
            if depth > 0 {
                walk(&p, depth - 1, group, out, skip);
            }
        } else if is_song(&p) && out.len() < 5000 {
            let title = title(&p);
            let folder = p.parent().and_then(|d| d.file_name()).map(|f| f.to_string_lossy().to_lowercase()).unwrap_or_default();
            out.push(Entry { key: format!("{} {}", title.to_lowercase(), folder), title, group: group.to_string(), path: p });
        }
    }
}

/// Add a song pack (a .zip of MIDI or MusicXML files) as its own folder in songs/.
/// Returns the pack's name and how many songs it added.
pub fn install_pack(base: &Path, zip_path: &Path) -> Result<(String, usize), String> {
    let f = std::fs::File::open(zip_path).map_err(|e| e.to_string())?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| format!("not a zip file ({e})"))?;
    // name it after the folder inside the zip when there is one, else after the zip itself
    let names: Vec<String> = (0..z.len()).filter_map(|i| z.by_index(i).ok().map(|e| e.name().to_string())).collect();
    let tops: std::collections::BTreeSet<&str> = names.iter().filter(|n| n.contains('/')).filter_map(|n| n.split('/').next()).collect();
    let stem = zip_path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Song pack".into());
    let name = if tops.len() == 1 && names.iter().all(|n| n.contains('/')) { tops.into_iter().next().unwrap_or_default().to_string() } else { stem };
    let name: String = name.chars().filter(|c| !r#"<>:"/\|?*"#.contains(*c)).collect::<String>().trim().to_string();
    if name.is_empty() || name == FREE_FOLDER {
        return Err("this pack needs another name".into());
    }
    let dir = songs_dir(base).join(&name);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut n = 0;
    for i in 0..z.len() {
        let mut e = z.by_index(i).map_err(|e| e.to_string())?;
        if e.is_dir() {
            continue;
        }
        let file = e.name().rsplit('/').next().unwrap_or_default().to_string();
        let file: String = file.chars().filter(|c| !r#"<>:"/\|?*"#.contains(*c)).collect();
        if file.starts_with('.') || !is_song(Path::new(&file)) {
            continue;
        }
        let mut data = Vec::new();
        std::io::Read::read_to_end(&mut e, &mut data).map_err(|e| e.to_string())?;
        std::fs::write(dir.join(&file), data).map_err(|e| e.to_string())?;
        n += 1;
    }
    if n == 0 {
        let _ = std::fs::remove_dir(&dir);
        return Err("no MIDI or MusicXML files in it".into());
    }
    Ok((name, n))
}

/// Everything in the library, free songs first.
pub fn scan(base: &Path, folders: &[String]) -> Vec<Entry> {
    let mut out = Vec::new();
    let songs = songs_dir(base);
    let free = songs.join(FREE_FOLDER);
    walk(&free, 0, FREE_FOLDER, &mut out, None);
    // each folder inside songs/ (a song pack) gets its own heading; loose files are "Your songs"
    let mut packs: Vec<PathBuf> = std::fs::read_dir(&songs)
        .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_dir() && *p != free).collect())
        .unwrap_or_default();
    packs.sort();
    walk(&songs, 0, "Your songs", &mut out, None);
    for p in packs {
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        walk(&p, 3, &name, &mut out, None);
    }
    for f in folders {
        let p = PathBuf::from(f);
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| f.clone());
        walk(&p, 4, &name, &mut out, None);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::title;
    use std::path::Path;
    #[test]
    fn titles() {
        assert_eq!(title(Path::new("Practice pack/08 Married Life (Up).mid")), "Married Life (Up)");
        assert_eq!(title(Path::new("12-my-song.mid")), "My Song");
        assert_eq!(title(Path::new("5-fur-elise.mid")), "Fur Elise");
        assert_eq!(title(Path::new("My Song (live).mid")), "My Song (live)");
        assert_eq!(title(Path::new("01_moonlight_sonata.midi")), "Moonlight Sonata");
        assert_eq!(title(Path::new("ode-to-joy.mid")), "Ode to Joy");
        assert_eq!(title(Path::new("Free songs/5-fur-elise.musicxml")), "F\u{fc}r Elise, opening (Beethoven)");
        assert_eq!(title(Path::new("123.mid")), "123");
    }
}
