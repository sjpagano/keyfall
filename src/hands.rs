//! Two hands that play a performance, seen from above.
//!
//! Works in millimetres on a real keyboard: x to the right from the first key's left edge, y into
//! the keys from their front edge, z up from the key tops. Every note already has a finger, so
//! the job is to be there in time: the wrist follows the smoothest path that keeps each hand over
//! its keys (found over the whole piece at once, so it sets off for a leap before the leap), and
//! each finger is bent from its knuckle to the exact key it has to press.

use crate::fingering::{is_black, key_pos};
use crate::perform::Performance;

/// Width of a white key.
pub const KEY_MM: f32 = 23.5;
/// How much height shows as "further up the screen": the camera looks from slightly in front.
const TILT: f32 = 0.24;
/// Path samples per second.
const RATE: f64 = 100.0;

/// Fingertips relative to the wrist for a relaxed right hand (thumb first): across, forward.
const REST: [[f32; 2]; 5] = [[-47.0, 121.0], [-25.0, 145.0], [-2.0, 150.0], [20.0, 147.0], [42.0, 136.0]];
/// The thumb when it has nothing to do: a little further out, nearly straight.
const REST_THUMB: [f32; 2] = [-68.0, 117.0];
/// Where the wrist is (y) with the fingers resting on white keys.
const WRIST_Y: f32 = -105.0;
/// Knuckles relative to the wrist: across, forward, up from the wrist's height. The thumb's is its base.
const KNUCKLE: [[f32; 3]; 5] = [[-23.0, 34.0, -8.0], [-25.0, 88.0, 7.0], [-2.5, 92.0, 9.5], [18.5, 87.0, 7.5], [37.0, 76.0, 2.0]];
const BONES: [[f32; 3]; 5] = [[46.0, 36.0, 31.0], [43.0, 25.0, 20.0], [48.0, 29.0, 21.0], [44.0, 27.0, 21.0], [36.0, 22.0, 19.0]];
/// Thickness (radius) at each joint, knuckle to tip.
const THICK: [[f32; 4]; 5] = [[13.0, 10.6, 9.4, 7.6], [10.8, 8.9, 7.7, 6.4], [11.0, 9.1, 7.9, 6.5], [10.4, 8.6, 7.5, 6.2], [9.4, 7.7, 6.7, 5.6]];

/// vec4s per hand in the shader's uniform.
pub const HAND_VECS: usize = 32;
pub type Packed = [[f32; 4]; HAND_VECS * 2];

struct Press {
    on: f64,
    off: f64,
    /// where the fingertip goes (mirrored x for the left hand)
    x: f32,
    y: f32,
    top: f32,
    pitch: u8,
    vel: f32,
}

struct Hand {
    right: bool,
    fingers: [Vec<Press>; 5],
    /// wrist path: across (mirrored for the left hand), forward, up, turn
    path: Vec<[f32; 4]>,
    /// how close the other hand is, 0..1
    near: Vec<f32>,
    used: bool,
}

pub struct Rig {
    hands: [Hand; 2],
    /// longest any finger had to be stretched past its real length to reach (1 = never)
    pub strain: f32,
    /// farthest a pressing fingertip was from its key at the moment it was struck, in mm
    pub miss: f32,
}

/// What one finger is pressing now, for the light on it.
#[derive(Clone, Copy, Default)]
pub struct Lit {
    pub pitch: u8,
    pub vel: f32,
    pub amount: f32,
}

pub struct Pose {
    /// joints per finger: knuckle, two joints, tip (x, y, z, radius) in mm on the keyboard
    pub fingers: [[[f32; 4]; 4]; 5],
    /// wrist (thumb side, little-finger side), elbow (same)
    pub arm: [[f32; 4]; 4],
    pub lit: [Lit; 5],
    strain: f32,
}

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// The smoothest path through weighted targets: minimises w (x - target)^2 plus bending and speed.
/// (A banded symmetric system, solved directly.)
fn smooth_path(target: &[f32], weight: &[f32], bend: f64, speed: f64) -> Vec<f32> {
    let n = target.len();
    if n < 4 {
        return target.to_vec();
    }
    // bands: main, +1, +2
    let mut a = vec![[0f64; 3]; n];
    let mut b = vec![0f64; n];
    for i in 0..n {
        a[i][0] = weight[i] as f64 + 1e-6;
        b[i] = (weight[i] as f64 + 1e-6) * target[i] as f64;
    }
    for i in 0..n - 1 {
        a[i][0] += speed;
        a[i + 1][0] += speed;
        a[i][1] -= speed;
    }
    for i in 0..n - 2 {
        let c = [1.0, -2.0, 1.0];
        for p in 0..3 {
            for q in p..3 {
                a[i + p][q - p] += bend * c[p] * c[q];
            }
        }
    }
    // LDL^T
    let mut l1 = vec![0f64; n];
    let mut l2 = vec![0f64; n];
    let mut d = vec![0f64; n];
    for i in 0..n {
        let mut di = a[i][0];
        if i >= 1 {
            di -= l1[i - 1] * l1[i - 1] * d[i - 1];
        }
        if i >= 2 {
            di -= l2[i - 2] * l2[i - 2] * d[i - 2];
        }
        d[i] = di.max(1e-12);
        if i + 1 < n {
            let mut v = a[i][1];
            if i >= 1 {
                v -= l2[i - 1] * d[i - 1] * l1[i - 1];
            }
            l1[i] = v / d[i];
        }
        if i + 2 < n {
            l2[i] = a[i][2] / d[i];
        }
    }
    let mut y = b;
    for i in 0..n {
        if i >= 1 {
            y[i] -= l1[i - 1] * y[i - 1];
        }
        if i >= 2 {
            y[i] -= l2[i - 2] * y[i - 2];
        }
    }
    for i in 0..n {
        y[i] /= d[i];
    }
    for i in (0..n).rev() {
        if i + 1 < n {
            y[i] -= l1[i] * y[i + 1];
        }
        if i + 2 < n {
            y[i] -= l2[i] * y[i + 2];
        }
    }
    y.iter().map(|&v| v as f32).collect()
}

fn turn(v: [f32; 2], a: f32) -> [f32; 2] {
    // + turns the fingers toward the little finger's side
    [v[0] * a.cos() + v[1] * a.sin(), v[1] * a.cos() - v[0] * a.sin()]
}

impl Rig {
    /// `first_key` is the lowest key shown; `centre` where the player sits (a pitch, may be fractional).
    pub fn new(p: &Performance, first_key: u8, centre: f32) -> Rig {
        let x0 = key_pos(first_key) - 0.5;
        let n = ((p.duration + 4.0) * RATE) as usize + 2;
        let cx = (key_pos(centre.round() as u8) - x0) * KEY_MM;
        let make = |right: bool| -> Hand {
            let side = if right { 1.0 } else { -1.0 };
            let mut fingers: [Vec<Press>; 5] = Default::default();
            for k in p.notes.iter().filter(|k| k.right == right) {
                let f = k.finger.clamp(1, 5) as usize - 1;
                let black = is_black(k.pitch);
                let y = if black { [62.0, 67.0, 70.0, 67.0, 63.0][f] } else { [17.0, 38.0, 44.0, 40.0, 30.0][f] };
                fingers[f].push(Press {
                    on: k.on,
                    off: k.off,
                    x: (key_pos(k.pitch) - x0) * KEY_MM * side,
                    y,
                    top: if black { 11.0 } else { 0.0 },
                    pitch: k.pitch,
                    vel: k.vel / 127.0,
                });
            }
            // with other fingers on black keys the whole hand is further in, so white keys are
            // played up there too, between the black ones
            let black: Vec<(f64, f64)> = fingers.iter().flatten().filter(|e| e.top > 0.0).map(|e| (e.on, e.off)).collect();
            for (f, list) in fingers.iter_mut().enumerate() {
                for e in list.iter_mut().filter(|e| e.top == 0.0) {
                    if black.iter().any(|b| b.0 < e.off.min(e.on + 0.25) && b.1.min(b.0 + 0.6) > e.on - 0.12) {
                        e.y = [34.0, 57.0, 61.0, 58.0, 54.0][f];
                    }
                }
            }
            for f in &mut fingers {
                f.sort_by(|a, b| a.on.total_cmp(&b.on));
            }
            let used = fingers.iter().any(|f| !f.is_empty());
            let body = cx * side;
            let path = Self::path(&fingers, n, body);
            Hand { right, fingers, path, near: Vec::new(), used }
        };
        let mut rig = Rig { hands: [make(false), make(true)], strain: 1.0, miss: 0.0 };
        rig.keep_apart();
        // check every press
        let (mut strain, mut miss) = (1.0f32, 0.0f32);
        for h in 0..2 {
            for f in 0..5 {
                for e in &rig.hands[h].fingers[f] {
                    let pose = rig.pose(h, e.on);
                    strain = strain.max(pose.strain);
                    let tip = pose.fingers[f][3];
                    let side = if h == 1 { 1.0 } else { -1.0 };
                    miss = miss.max(((tip[0] - e.x * side).powi(2) + (tip[1] - e.y).powi(2)).sqrt());
                }
            }
        }
        rig.strain = strain;
        rig.miss = miss;
        rig
    }

    /// The forearm comes from an elbow beside the body; the hand turns part of the way with it.
    fn yaw(x: f32, body: f32) -> f32 {
        let elbow = body + 250.0;
        (((x - elbow) / 420.0).atan() * 0.45).clamp(-0.32, 0.3)
    }

    fn path(fingers: &[Vec<Press>; 5], n: usize, body: f32) -> Vec<[f32; 4]> {
        const PASSES: usize = 11;
        let at = |t: f64| ((t * RATE).round().max(0.0) as usize).min(n - 1);
        // at every sample, which fingers are down (from just before to just after)
        let mut downs: Vec<Vec<(usize, usize, f32)>> = vec![Vec::new(); n];
        for (f, list) in fingers.iter().enumerate() {
            for (k, e) in list.iter().enumerate() {
                let (a, b) = (at(e.on - 0.03), at(e.off.min(e.on + 1.2)));
                for (i, d) in downs.iter_mut().enumerate().take(b + 1).skip(a) {
                    let since = (i - a) as f32 / RATE as f32;
                    d.push((f, k, 1.0 + 3.0 * (-since * 9.0).exp()));
                }
            }
        }
        let mut turnv = vec![0f32; n];
        let mut boost = vec![[1f32; 5]; n];
        let mut push = vec![0f32; n];
        // how far apart the outer keys of the moment are
        let span: Vec<f32> = downs
            .iter()
            .map(|d| {
                let x = d.iter().map(|&(f, k, _)| fingers[f][k].x);
                (x.clone().fold(f32::MIN, f32::max) - x.fold(f32::MAX, f32::min)).max(0.0)
            })
            .collect();
        let mut xs = vec![body; n];
        let mut ys = vec![WRIST_Y; n];
        for pass in 0..PASSES {
            let (mut tx, mut ty, mut w) = (vec![0f32; n], vec![WRIST_Y; n], vec![0f32; n]);
            for i in 0..n {
                if downs[i].is_empty() {
                    continue;
                }
                let (mut sx, mut sy, mut sw) = (0.0, 0.0, 0.0);
                for &(f, k, wt) in &downs[i] {
                    let e = &fingers[f][k];
                    let r = turn(REST[f], turnv[i]);
                    // the thumb can reach under or out, so it steers the hand less
                    let wt = wt * boost[i][f] * if f > 0 { 1.0 } else if downs[i].len() > 1 { 0.25 } else { 0.6 };
                    sx += (e.x - r[0]) * wt;
                    sy += (e.y - r[1]) * wt;
                    sw += wt;
                }
                tx[i] = sx / sw;
                // a wide chord flattens the hand and brings it closer
                ty[i] = sy / sw + ((span[i] - 105.0).max(0.0) * 0.32).min(26.0) + push[i];
                w[i] = sw;
            }
            xs = smooth_path(&tx, &w, 9.0e3, 6.0);
            ys = smooth_path(&ty, &w, 2.0e4, 10.0);
            for i in 0..n {
                turnv[i] = Self::yaw(xs[i], body);
            }
            // stretched over a wide chord, the hand lies straight on the keys
            for (t, s) in turnv.iter_mut().zip(&span) {
                *t *= 1.0 - 0.85 * smooth((s - 85.0) / 60.0);
            }
            turnv = smooth_path(&turnv, &vec![1.0; n], 4.0e4, 10.0);
            if pass + 1 == PASSES {
                break;
            }
            // pull harder where a finger still can't get to its key
            let mut fine = true;
            for i in 0..n {
                for &(f, k, _) in &downs[i] {
                    let e = &fingers[f][k];
                    let kn = turn([KNUCKLE[f][0], KNUCKLE[f][1]], turnv[i]);
                    let d = [e.x - xs[i] - kn[0], e.y - ys[i] - kn[1], 38.0];
                    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                    let reach: f32 = BONES[f].iter().sum();
                    if len > reach + 3.0 {
                        boost[i][f] = (boost[i][f] * 3.0).min(1.0e5);
                        push[i] = (push[i] + 5.0).min(35.0);
                        fine = false;
                    }
                }
            }
            if fine {
                break;
            }
        }
        // the wrist floats up when nothing is held
        let tz: Vec<f32> = downs.iter().map(|d| if d.is_empty() { 53.0 } else { 42.0 }).collect();
        let zs = smooth_path(&tz, &vec![1.0; n], 3.0e4, 4.0);
        (0..n).map(|i| [xs[i], ys[i], zs[i], turnv[i]]).collect()
    }

    /// Hands that share the same few keys: the right goes over and further in, the left stays out.
    fn keep_apart(&mut self) {
        if !self.hands[0].used || !self.hands[1].used {
            return;
        }
        let n = self.hands[0].path.len();
        let near: Vec<f32> = (0..n)
            .map(|i| {
                let gap = self.hands[1].path[i][0] + self.hands[0].path[i][0]; // the left is mirrored
                smooth((150.0 - gap) / 90.0)
            })
            .collect();
        let near = smooth_path(&near, &vec![1.0; n], 3.0e4, 10.0);
        for (i, k) in near.iter().enumerate() {
            self.hands[1].path[i][2] += 13.0 * k;
            self.hands[1].path[i][1] += 8.0 * k;
            self.hands[0].path[i][2] -= 5.0 * k;
            self.hands[0].path[i][1] -= 5.0 * k;
        }
        self.hands[0].near = near.clone();
        self.hands[1].near = near;
    }

    fn wrist(&self, h: usize, t: f64) -> [f32; 4] {
        let p = &self.hands[h].path;
        let x = (t * RATE).clamp(0.0, (p.len() - 2) as f64);
        let i = x as usize;
        let f = (x - i as f64) as f32;
        let mut o = [0.0; 4];
        for k in 0..4 {
            o[k] = p[i][k] + (p[i + 1][k] - p[i][k]) * f;
        }
        o
    }

    pub fn pose(&self, h: usize, t: f64) -> Pose {
        let hand = &self.hands[h];
        let w = self.wrist(h, t);
        let side = if hand.right { 1.0 } else { -1.0 };
        let near = hand.near.get((t * RATE).max(0.0) as usize).copied().unwrap_or(0.0).clamp(0.0, 1.0);
        // 1. fingertips
        let mut tip = [[0f32; 3]; 5];
        let mut hold = [0f32; 5];
        let mut lit = [Lit::default(); 5];
        for f in 0..5 {
            // (a free thumb is tucked in when the other hand is next to it)
            let rest = if f == 0 { [REST_THUMB[0] + 24.0 * near, REST_THUMB[1] - 4.0 * near] } else { REST[f] };
            let r = turn(rest, w[3]);
            let idle = [w[0] + r[0], (w[1] + r[1]).min(122.0)];
            let list = &hand.fingers[f];
            let k = list.partition_point(|e| e.on <= t);
            let last = k.checked_sub(1).map(|k| &list[k]);
            let next = list.get(k);
            let mut p = idle;
            let mut press = 0f32;
            let mut top = if idle[1] > 48.0 { 11.0 } else { 0.0 };
            if let Some(e) = last {
                // stays on the key while it's down, then lets go
                let until = next.map_or(f64::MAX, |n| n.on);
                let gone = ((t - e.off) as f32 / 0.09f32.min((until - e.off).max(0.02) as f32)).max(0.0);
                let k = 1.0 - smooth(gone);
                p = [p[0] + (e.x - p[0]) * k, p[1] + (e.y - p[1]) * k];
                press = 1.0 - smooth((t - e.off) as f32 / 0.085);
                top += (e.top - top) * k;
                if press > 0.0 {
                    let age = (t - e.on) as f32;
                    lit[f] = Lit { pitch: e.pitch, vel: e.vel, amount: press * (0.55 + 0.45 * (-age * 4.0).exp()) };
                }
            }
            hold[f] = press;
            let mut lift = 15.0;
            if let Some(e) = next {
                let free = last.map_or(0.2, |l| (e.on - l.off).max(0.02) as f32).min(0.2);
                let left = (e.on - t) as f32;
                let k = smooth(1.0 - (left - 0.02) / (free - 0.02).max(0.012));
                p = [p[0] + (e.x - p[0]) * k, p[1] + (e.y - p[1]) * k];
                top += (e.top - top) * k;
                lift = 13.0 + 9.0 * e.vel * k;
                // comes down onto the key over the last few hundredths of a second
                let fall = (free * 0.7).min(0.075);
                let d = 1.0 - (left / fall).clamp(0.0, 1.0);
                press = press.max(d * d);
                hold[f] = hold[f].max(k.powi(4));
            }
            // on its way between keys a finger stays near its place in the hand, and the hand carries it
            let far = p[0] - idle[0];
            let most = 24.0 + 220.0 * hold[f];
            p[0] = idle[0] + far.clamp(-most, most);
            // the key goes down about 9 mm under the finger
            tip[f] = [p[0], p[1], THICK[f][3] + top + lift * (1.0 - press) - 7.0 * press];
        }
        // free fingers make room for the ones that are playing
        for f in 2..5 {
            let min = tip[f - 1][0] + 15.0;
            if tip[f][0] < min {
                tip[f][0] += (min - tip[f][0]) * (1.0 - hold[f]);
            }
        }
        for f in (1..4).rev() {
            let max = tip[f + 1][0] - 15.0;
            if tip[f][0] > max {
                tip[f][0] += (max - tip[f][0]) * (1.0 - hold[f]);
            }
        }
        // and don't reach far past a neighbour that is pressing, or they would lie across it
        for f in 1..5 {
            for g in [f - 1, f + 1] {
                if g == 0 || g > 4 {
                    continue;
                }
                let max = tip[g][1] + (REST[f][1] - REST[g][1]) + 12.0;
                if tip[f][1] > max {
                    tip[f][1] += (max - tip[f][1]) * (hold[g] - hold[f]).max(0.0);
                }
            }
        }
        // neighbours fan out from their knuckles, never across each other
        let root = |f: usize| {
            let kn = turn([KNUCKLE[f][0], KNUCKLE[f][1]], w[3]);
            [w[0] + kn[0], w[1] + kn[1]]
        };
        let aim = |tip: &[f32; 3], f: usize| {
            let b = root(f);
            (tip[0] - b[0]).atan2((tip[1] - b[1]).max(8.0))
        };
        for (f, g) in [(2, 1), (3, 2), (4, 3), (3, 4), (2, 3), (1, 2)] {
            // g is the one to respect; f has to stay on its side of it
            let side = if f > g { 1.0 } else { -1.0 };
            let (a, b) = (aim(&tip[f], f), aim(&tip[g], g));
            let short = (b - a) * side - 0.10;
            if short > 0.0 {
                let turn_by = short * side * (1.0 - hold[f]);
                let c = root(f);
                let v = turn([tip[f][0] - c[0], tip[f][1] - c[1]], turn_by);
                tip[f][0] = c[0] + v[0];
                tip[f][1] = c[1] + v[1];
            }
        }
        // 2. bones
        let mut fingers = [[[0f32; 4]; 4]; 5];
        let mut strain = 1.0f32;
        for f in 0..5 {
            let kn = turn([KNUCKLE[f][0], KNUCKLE[f][1]], w[3]);
            let mut base = [w[0] + kn[0], w[1] + kn[1], w[2] + KNUCKLE[f][2]];
            let mut l = BONES[f];
            let len = |b: [f32; 3]| ((tip[f][0] - b[0]).powi(2) + (tip[f][1] - b[1]).powi(2) + (tip[f][2] - b[2]).powi(2)).sqrt();
            let reach: f32 = l.iter().sum::<f32>() * 0.992;
            // the palm opens a little toward a far key
            let over = (len(base) - reach).max(0.0);
            if over > 0.0 {
                let k = over.min(9.0) / len(base);
                for a in 0..3 {
                    base[a] += (tip[f][a] - base[a]) * k;
                }
            }
            let d = len(base);
            if d > reach {
                let s = d / reach;
                l = l.map(|x| x * s);
                if hold[f] > 0.99 {
                    strain = strain.max(s);
                }
            }
            let j = bend(base, tip[f], l, f == 0);
            for (k, q) in j.iter().enumerate() {
                fingers[f][k] = [q[0] * side, q[1], q[2], THICK[f][k]];
            }
        }
        // 3. arm
        let body = w[0] - ((w[3] / 0.45).tan()) * 420.0;
        let a = turn([13.0, 0.0], w[3]);
        let elbow = [body, w[1] - 420.0];
        let arm = [
            [(w[0] - a[0]) * side, w[1] - a[1], w[2] - 2.0, 16.0],
            [(w[0] + a[0]) * side, w[1] + a[1], w[2] - 4.0, 15.5],
            [(elbow[0] - 19.0) * side, elbow[1], 60.0, 30.0],
            [(elbow[0] + 19.0) * side, elbow[1], 58.0, 30.0],
        ];
        Pose { fingers, arm, lit, strain }
    }

    /// Both hands for the shader, in pixels. `front` is the y of the keys' front edge, `ppm`
    /// pixels per millimetre.
    #[allow(clippy::too_many_arguments)]
    pub fn pack(&self, t: f64, front: f32, ppm: f32, ghost: bool, skin: [f32; 3], sleeve: [f32; 3], light: &dyn Fn(&Lit) -> [f32; 3]) -> (Packed, [Option<[f32; 4]>; 2]) {
        let mut out: Packed = [[0.0; 4]; HAND_VECS * 2];
        let mut area = [None; 2];
        let px = |q: [f32; 4]| [q[0] * ppm, front - (q[1] + q[2] * TILT) * ppm, q[2] * ppm, q[3] * ppm];
        for h in 0..2 {
            if !self.hands[h].used {
                continue;
            }
            let p = self.pose(h, t);
            let o = &mut out[h * HAND_VECS..(h + 1) * HAND_VECS];
            for f in 0..5 {
                for j in 0..4 {
                    o[f * 4 + j] = px(p.fingers[f][j]);
                }
                let c = light(&p.lit[f]);
                o[25 + f] = [c[0], c[1], c[2], p.lit[f].amount];
            }
            for j in 0..4 {
                o[20 + j] = px(p.arm[j]);
            }
            o[24] = [ppm, ghost as u8 as f32, if self.hands[h].right { 1.0 } else { -1.0 }, 1.0];
            o[30] = [skin[0], skin[1], skin[2], 0.0];
            o[31] = [sleeve[0], sleeve[1], sleeve[2], 58.0 * ppm];
            let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for q in &o[..24] {
                let m = q[3] + 14.0 * ppm;
                x0 = x0.min(q[0] - m);
                x1 = x1.max(q[0] + m);
                y0 = y0.min(q[1] - m);
                y1 = y1.max(q[1] + m);
            }
            area[h] = Some([x0, y0, x1, y1]);
        }
        (out, area)
    }
}

/// Joints of a finger from its knuckle to its tip: bent so it just reaches, arching up (the thumb
/// arches out to its side).
fn bend(a: [f32; 3], b: [f32; 3], l: [f32; 3], thumb: bool) -> [[f32; 3]; 4] {
    let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let dist = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1.0);
    // chain in its own plane for a given bend
    let chain = |c: f32| -> [[f32; 2]; 3] {
        let (c1, c2) = if thumb { (c * 0.6, c) } else { (c, c * 0.62) };
        let p1 = [l[0], 0.0];
        let p2 = [p1[0] + l[1] * c1.cos(), -l[1] * c1.sin()];
        let p3 = [p2[0] + l[2] * (c1 + c2).cos(), p2[1] - l[2] * (c1 + c2).sin()];
        [p1, p2, p3]
    };
    let far = |c: f32| {
        let p = chain(c)[2];
        (p[0] * p[0] + p[1] * p[1]).sqrt()
    };
    let (mut lo, mut hi) = (0.0f32, 1.75f32);
    for _ in 0..24 {
        let m = (lo + hi) * 0.5;
        if far(m) > dist {
            lo = m;
        } else {
            hi = m;
        }
    }
    let p = chain((lo + hi) * 0.5);
    // turn the chain so its end lies on the line to the tip
    let e = p[2];
    let el = (e[0] * e[0] + e[1] * e[1]).sqrt().max(1e-3);
    let (ec, es) = (e[0] / el, e[1] / el);
    let u = [d[0] / dist, d[1] / dist, d[2] / dist];
    // the direction the joints bulge toward
    let out = if thumb { [-0.75, -0.1, 0.55] } else { [0.0, 0.0, 1.0] };
    let k = out[0] * u[0] + out[1] * u[1] + out[2] * u[2];
    let mut v = [out[0] - u[0] * k, out[1] - u[1] * k, out[2] - u[2] * k];
    let vl = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-3);
    v = v.map(|x| x / vl);
    let place = |q: [f32; 2]| {
        // rotate by minus the end's angle
        let (s, t) = (q[0] * ec + q[1] * es, q[1] * ec - q[0] * es);
        [a[0] + u[0] * s + v[0] * t, a[1] + u[1] * s + v[1] * t, a[2] + u[2] * s + v[2] * t]
    };
    [a, place(p[0]), place(p[1]), b]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::perform::{perform, Options};
    use crate::song::Song;

    #[test]
    fn a_finger_ends_where_it_should() {
        let j = bend([0.0, 0.0, 50.0], [5.0, 55.0, 8.0], BONES[2], false);
        for (k, l) in BONES[2].iter().enumerate() {
            let d: f32 = (0..3).map(|a| (j[k + 1][a] - j[k][a]).powi(2)).sum::<f32>().sqrt();
            assert!((d - l).abs() < 0.5, "bone {k}: {d} not {l}");
        }
        assert!(j[1][2] > 50.0 * 0.7, "arches up: {j:?}");
    }

    fn cross(a: [f32; 4], b: [f32; 4], c: [f32; 4], d: [f32; 4]) -> bool {
        let side = |p: [f32; 4], q: [f32; 4], r: [f32; 4]| (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0]) > 0.0;
        side(a, b, c) != side(a, b, d) && side(c, d, a) != side(c, d, b)
    }

    /// Fingertips are on their keys when they strike, in the free songs and in PV_MIDI's folder.
    #[test]
    fn fingertips_land_on_their_keys() {
        let mut files: Vec<_> = std::fs::read_dir("assets/songs").unwrap().map(|e| e.unwrap().path()).collect();
        if let Ok(dir) = std::env::var("PV_MIDI") {
            files.extend(std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()));
        }
        files.sort();
        for f in files {
            let Ok(s) = Song::load(&f) else { continue };
            let up = crate::learn::auto_upper(&s);
            let p = perform(&s, &up, &Options { max_secs: 50.0, from: None, ..Default::default() }).unwrap();
            let r = Rig::new(&p, 21, 62.0);
            // how much of the time two fingers lie across each other (the thumb may pass under)
            let (mut crossed, mut all) = (0, 0);
            for i in 0..(p.duration * 30.0) as usize {
                for h in 0..2 {
                    let q = r.pose(h, i as f64 / 30.0).fingers;
                    all += 1;
                    crossed += (1..4).any(|f| (0..9).any(|k| cross(q[f][k / 3], q[f][k / 3 + 1], q[f + 1][k % 3], q[f + 1][k % 3 + 1]))) as usize;
                }
            }
            let crossed = crossed as f32 / all as f32 * 100.0;
            println!("{:44.44} strain {:.2} miss {:.1} mm crossed {crossed:.1}%", f.file_stem().unwrap().to_string_lossy(), r.strain, r.miss);
            // a black key is 14 mm wide (band arrangements in PV_MIDI can be more than two hands can play)
            assert!(!f.starts_with("assets") || (r.miss < 6.0 && crossed < 1.0), "{}: {} {crossed}", f.display(), r.miss);
        }
    }
}
