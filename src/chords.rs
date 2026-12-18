//! Chord names from the notes being held, e.g. "C", "Am7", "F/A", "G7sus4".

/// (intervals above the root, suffix). Listed roughly most to least common, so ties go to the
/// simpler name.
const SHAPES: &[(&[u8], &str)] = &[
    (&[0, 4, 7], ""),
    (&[0, 3, 7], "m"),
    (&[0, 4, 7, 10], "7"),
    (&[0, 4, 7, 11], "maj7"),
    (&[0, 3, 7, 10], "m7"),
    (&[0, 5, 7], "sus4"),
    (&[0, 2, 7], "sus2"),
    (&[0, 3, 6], "dim"),
    (&[0, 4, 8], "aug"),
    (&[0, 4, 7, 9], "6"),
    (&[0, 3, 7, 9], "m6"),
    (&[0, 2, 4, 7], "add9"),
    (&[0, 2, 3, 7], "m(add9)"),
    (&[0, 2, 4, 7, 10], "9"),
    (&[0, 2, 4, 7, 11], "maj9"),
    (&[0, 2, 3, 7, 10], "m9"),
    (&[0, 3, 6, 10], "m7\u{266d}5"),
    (&[0, 3, 6, 9], "dim7"),
    (&[0, 5, 7, 10], "7sus4"),
    (&[0, 3, 7, 11], "m(maj7)"),
    (&[0, 4, 8, 10], "7#5"),
    (&[0, 4, 6, 10], "7\u{266d}5"),
    (&[0, 2, 4, 7, 9], "6/9"),
    (&[0, 1, 4, 7, 10], "7\u{266d}9"),
    (&[0, 4, 6, 7, 11], "maj7#11"),
    (&[0, 4, 6, 7, 10], "7#11"),
    (&[0, 3, 4, 7, 10], "7#9"),
    (&[0, 2, 5, 7, 10], "9sus4"),
    (&[0, 2, 3, 7, 11], "m(maj9)"),
    (&[0, 2, 3, 5, 7, 10], "m11"),
    (&[0, 2, 4, 7, 9, 10], "13"),
    (&[0, 2, 4, 7, 9, 11], "maj13"),
    (&[0, 2, 4, 6, 7, 11], "maj9#11"),
    (&[0, 7], "5"),
];

const SHARP_NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
const FLAT_NAMES: [&str; 12] = ["C", "D\u{266d}", "D", "E\u{266d}", "E", "F", "G\u{266d}", "G", "A\u{266d}", "A", "B\u{266d}", "B"];

/// Name the chord made by these MIDI pitches, or None if it isn't a recognizable chord.
pub fn name(pitches: &[u8], flats: bool) -> Option<String> {
    if pitches.len() < 2 {
        return None;
    }
    let bass = *pitches.iter().min()? % 12;
    let mut set = [false; 12];
    for p in pitches {
        set[(p % 12) as usize] = true;
    }
    let n = set.iter().filter(|x| **x).count();
    if n < 2 {
        return None;
    }
    let names = if flats { &FLAT_NAMES } else { &SHARP_NAMES };
    // best = fewest unexplained notes, then a missing fifth only, then root in the bass, then simpler
    let mut best: Option<(i32, String)> = None;
    for root in 0..12u8 {
        if !set[root as usize] {
            continue;
        }
        for (rank, (iv, suf)) in SHAPES.iter().enumerate() {
            let pcs: Vec<u8> = iv.iter().map(|i| (root + i % 12) % 12).collect();
            let fifth = (root + 7) % 12;
            // every chord tone must be there, except the fifth may be left out of 4+ note chords
            let missing: Vec<u8> = pcs.iter().copied().filter(|pc| !set[*pc as usize]).collect();
            let fifth_only = missing.len() == 1 && missing[0] == fifth && iv.len() >= 4;
            if !missing.is_empty() && !fifth_only {
                continue;
            }
            if pcs.iter().filter(|pc| set[**pc as usize]).count() != n {
                continue; // a held note this shape doesn't explain
            }
            let score = rank as i32 + if root == bass { 0 } else { 30 } + if fifth_only { 8 } else { 0 };
            if best.as_ref().is_none_or(|b| score < b.0) {
                let mut s = format!("{}{}", names[root as usize], suf);
                if root != bass {
                    s = format!("{s}/{}", names[bass as usize]);
                }
                best = Some((score, s));
            }
        }
    }
    best.map(|b| b.1)
}

#[cfg(test)]
mod tests {
    use super::name;

    #[test]
    fn common_chords() {
        assert_eq!(name(&[60, 64, 67], false).as_deref(), Some("C"));
        assert_eq!(name(&[57, 60, 64], false).as_deref(), Some("Am"));
        assert_eq!(name(&[64, 67, 72], false).as_deref(), Some("C/E"));
        assert_eq!(name(&[55, 59, 62, 65], false).as_deref(), Some("G7"));
        assert_eq!(name(&[48, 52, 59], false).as_deref(), Some("Cmaj7"), "no fifth");
        assert_eq!(name(&[61, 65, 68], true).as_deref(), Some("D\u{266d}"));
        assert_eq!(name(&[60, 62, 67], false).as_deref(), Some("Csus2"));
        assert_eq!(name(&[60, 61], false), None);
        assert_eq!(name(&[54, 58, 65, 72], true).as_deref(), Some("G\u{266d}maj7#11"), "no fifth");
        assert_eq!(name(&[48, 52, 55, 58, 63], false).as_deref(), Some("C7#9"));
    }
}
