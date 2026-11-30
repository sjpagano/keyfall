//! Finger numbers worked out for each hand when a file doesn't come with them.
//!
//! Each hand's notes become a chain of moments (a note, or a chord). Every moment gets the
//! fingering that keeps the whole chain cheapest: hand stretches, a finger crossing that isn't a
//! thumb passing under, the same finger on two keys in a row and thumbs on black keys all cost.

use crate::song::SongNote;

/// Fill in `finger` for every note (except drums) from the hand the note belongs to.
pub fn auto(notes: &mut [SongNote], upper: &dyn Fn(&SongNote) -> bool) {
    for right in [true, false] {
        let idx: Vec<usize> = (0..notes.len()).filter(|&i| notes[i].ch != 9 && upper(&notes[i]) == right).collect();
        hand(notes, &idx, right);
    }
}

struct Moment {
    /// Note indices, rising along the hand (thumb side first): pitch up for the right hand, down for the left.
    notes: Vec<usize>,
    start: f64,
    end: f64,
}

/// (comfortable span low, high, widest reach) in semitones between two fingers, a < b.
fn span(a: u8, b: u8) -> (i32, i32, i32) {
    match (a, b) {
        (1, 2) => (1, 4, 8),
        (1, 3) => (2, 6, 10),
        (1, 4) => (4, 8, 11),
        (1, 5) => (5, 9, 12),
        (2, 3) => (1, 2, 4),
        (2, 4) => (2, 4, 6),
        (2, 5) => (4, 6, 8),
        (3, 4) => (1, 2, 3),
        (3, 5) => (2, 4, 6),
        _ => (1, 2, 4), // 4-5
    }
}

fn is_black(p: u8) -> bool {
    matches!(p % 12, 1 | 3 | 6 | 8 | 10)
}

/// Cost of `d` semitones (toward the little finger) between fingers a < b.
fn stretch(a: u8, b: u8, d: i32) -> f32 {
    let (lo, hi, reach) = span(a, b);
    // a hand at rest covers about two semitones per finger
    let natural = ((b - a) as i32 - ((d.min(8) as f32) / 2.0).round() as i32).abs() as f32 * 0.15;
    natural + if d < lo {
        (lo - d) as f32 * 0.6
    } else if d > hi {
        (d - hi) as f32 + (d - reach).max(0) as f32 * 2.0
    } else {
        0.0
    }
}

/// Moving from finger fa on key x to finger fb on key y (keys mirrored so + is toward the little finger).
fn step_cost(x: i32, fa: u8, y: i32, fb: u8) -> f32 {
    let d = y - x;
    if fa == fb {
        return if d == 0 { 0.0 } else { 4.0 + d.abs() as f32 * 0.5 };
    }
    if d == 0 {
        return 2.0;
    }
    let cross = |under: u8, over_d: i32| -> f32 {
        // the thumb passes under (or a finger goes over the thumb): fine up to a fourth
        if over_d <= 5 && under <= 4 {
            1.5 + over_d as f32 * 0.2 + if under == 4 { 0.8 } else { 0.0 }
        } else {
            8.0
        }
    };
    if fb > fa {
        if d > 0 {
            stretch(fa, fb, d)
        } else if fa == 1 {
            cross(fb, -d)
        } else {
            10.0
        }
    } else if d < 0 {
        stretch(fb, fa, -d)
    } else if fb == 1 {
        cross(fa, d)
    } else {
        10.0
    }
}

fn hand(notes: &mut [SongNote], idx: &[usize], right: bool) {
    let key = |p: u8| if right { p as i32 } else { -(p as i32) };
    // moments: notes starting within 40 ms of each other
    let mut moments: Vec<Moment> = Vec::new();
    for &i in idx {
        let n = &notes[i];
        match moments.last_mut() {
            Some(m) if n.start - m.start < 0.04 => {
                if !m.notes.iter().any(|&j| notes[j].pitch == n.pitch) {
                    m.notes.push(i);
                }
                m.end = m.end.max(n.end);
            }
            _ => moments.push(Moment { notes: vec![i], start: n.start, end: n.end }),
        }
    }
    for m in &mut moments {
        m.notes.sort_by_key(|&i| key(notes[i].pitch));
    }
    // fingerings each moment could use: rising finger numbers along the hand
    let combos = |k: usize| -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        for mask in 1u32..32 {
            if mask.count_ones() as usize == k {
                out.push((0..5u8).filter(|b| mask & (1 << b) != 0).map(|b| b + 1).collect());
            }
        }
        out
    };
    let cands: Vec<Vec<(Vec<u8>, f32)>> = moments
        .iter()
        .map(|m| {
            if m.notes.len() > 5 {
                return Vec::new();
            }
            combos(m.notes.len())
                .into_iter()
                .map(|f| {
                    let mut c = 0.0;
                    for w in 0..f.len() {
                        let p = notes[m.notes[w]].pitch;
                        if is_black(p) && f[w] == 1 && f.len() > 1 {
                            c += 1.0;
                        }
                        if w > 0 {
                            let d = key(p) - key(notes[m.notes[w - 1]].pitch);
                            let (_, hi, reach) = span(f[w - 1], f[w]);
                            c += (d - hi).max(0) as f32 * 0.8 + (d - reach).max(0) as f32 * 4.0;
                            c += ((f[w] - f[w - 1]) as i32 - ((d.min(8) as f32) / 2.0).round() as i32).abs() as f32 * 0.3;
                        }
                    }
                    (f, c)
                })
                .collect()
        })
        .collect();
    // cheapest chain
    let mut best: Vec<Vec<(f32, usize)>> = Vec::with_capacity(moments.len());
    for i in 0..moments.len() {
        let mut row = Vec::with_capacity(cands[i].len());
        for (f, c) in &cands[i] {
            let m = &moments[i];
            let lo = (key(notes[m.notes[0]].pitch), f[0]);
            let hi = (key(notes[*m.notes.last().unwrap()].pitch), *f.last().unwrap());
            let black = |p: u8, fi: u8| -> f32 {
                if !is_black(p) { 0.0 } else if fi == 1 { 1.0 } else if fi == 5 { 0.5 } else { 0.0 }
            };
            let own = c + if m.notes.len() == 1 { black(notes[m.notes[0]].pitch, f[0]) } else { 0.0 };
            let mut pick = (own, usize::MAX);
            if i > 0 && !cands[i - 1].is_empty() {
                let pm = &moments[i - 1];
                let gap = m.start - pm.end;
                let jump = (lo.0 - key(notes[pm.notes[0]].pitch)).abs() > 12;
                pick = (f32::MAX, 0);
                for (pi, (pf, _)) in cands[i - 1].iter().enumerate() {
                    let plo = (key(notes[pm.notes[0]].pitch), pf[0]);
                    let phi = (key(notes[*pm.notes.last().unwrap()].pitch), *pf.last().unwrap());
                    let mut t = (step_cost(plo.0, plo.1, lo.0, lo.1) + step_cost(phi.0, phi.1, hi.0, hi.1)) * 0.5;
                    if jump {
                        t = t.min(1.0); // the hand moves to a new place anyway
                    } else if gap > 0.5 {
                        t *= 0.4; // time to move the hand
                    }
                    let total = best[i - 1][pi].0 + t + own;
                    if total < pick.0 {
                        pick = (total, pi);
                    }
                }
            }
            row.push(pick);
        }
        best.push(row);
    }
    // walk back from the cheapest end of each unbroken chain
    let mut i = moments.len();
    let mut follow: Option<usize> = None;
    while i > 0 {
        i -= 1;
        if cands[i].is_empty() {
            follow = None;
            continue;
        }
        let c = match follow {
            Some(c) => c,
            None => (0..best[i].len()).min_by(|&a, &b| best[i][a].0.partial_cmp(&best[i][b].0).unwrap()).unwrap(),
        };
        for (w, &ni) in moments[i].notes.iter().enumerate() {
            notes[ni].finger = cands[i][c].0[w];
        }
        let prev = best[i][c].1;
        follow = if prev == usize::MAX { None } else { Some(prev) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(pitches: &[u8], track: u8) -> Vec<SongNote> {
        pitches
            .iter()
            .enumerate()
            .map(|(i, &p)| SongNote { pitch: p, vel: 80, ch: 0, track, start: i as f64 * 0.4, end: i as f64 * 0.4 + 0.38, finger: 0 })
            .collect()
    }

    fn fingers(n: &[SongNote]) -> Vec<u8> {
        n.iter().map(|n| n.finger).collect()
    }

    #[test]
    fn five_finger_position() {
        let mut n = line(&[60, 62, 64, 65, 67, 65, 64, 62, 60], 0);
        auto(&mut n, &|_| true);
        assert_eq!(fingers(&n), vec![1, 2, 3, 4, 5, 4, 3, 2, 1]);
    }

    #[test]
    fn scale_passes_the_thumb_under() {
        let mut n = line(&[60, 62, 64, 65, 67, 69, 71, 72], 0);
        auto(&mut n, &|_| true);
        let f = fingers(&n);
        assert_eq!(f[0], 1);
        assert_eq!(*f.last().unwrap(), 5);
        // exactly one thumb crossing, onto the F or the G
        assert_eq!(f.iter().filter(|&&x| x == 1).count(), 2, "{f:?}");
    }

    #[test]
    fn left_hand_mirrors() {
        // C3 G3 C3 under the left hand: little finger on the low C, thumb on the G
        let mut n = line(&[48, 55, 48], 1);
        auto(&mut n, &|_| false);
        assert_eq!(fingers(&n), vec![5, 1, 5]);
        // a C major triad in the left hand: 5 3 1 from the bottom
        let mut c: Vec<SongNote> = [48u8, 52, 55].iter().map(|&p| SongNote { pitch: p, vel: 80, ch: 0, track: 1, start: 0.0, end: 1.0, finger: 0 }).collect();
        auto(&mut c, &|_| false);
        assert_eq!(fingers(&c), vec![5, 3, 1]);
    }
}

#[cfg(test)]
mod compare {
    /// How close the automatic fingering gets to the free songs' written fingering.
    #[test]
    #[ignore]
    fn against_free_songs() {
        for e in std::fs::read_dir("assets/songs").unwrap() {
            let p = e.unwrap().path();
            if p.extension().is_some_and(|x| x == "musicxml") {
                let s = crate::song::Song::load(&p).unwrap();
                let mut auto = s.notes.clone();
                super::auto(&mut auto, &|n| n.track == 0);
                let same = auto.iter().zip(&s.notes).filter(|(a, b)| a.finger == b.finger).count();
                println!("{}: {same}/{} match", p.display(), s.notes.len());
                for hand in [0u8, 1] {
                    let f: String = s.notes.iter().filter(|n| n.track == hand).take(40).map(|n| (b'0' + n.finger) as char).collect();
                    let a: String = auto.iter().zip(&s.notes).filter(|(_, n)| n.track == hand).take(40).map(|(n, _)| (b'0' + n.finger) as char).collect();
                    println!("  file {f}\n  auto {a}");
                }
            }
        }
    }
}
