//! The daily session: know your keys, a tune in new keys, then nonstop reading, one after the other.

/// (drill, share of the time)
pub const STEPS: [(&str, &str, f64); 3] = [("keys", "Know your keys", 0.35), ("shift", "Same tune, new key", 0.25), ("flow", "Nonstop reading", 0.4)];

#[derive(Clone, Debug, PartialEq)]
pub struct Daily {
    pub minutes: u32,
    pub step: usize,
    /// seconds left in this step
    pub left: f64,
    last: f64,
}

impl Daily {
    pub fn new(minutes: u32, now: f64) -> Daily {
        let mut d = Daily { minutes, step: 0, left: 0.0, last: now };
        d.left = d.length(0);
        d
    }

    fn length(&self, step: usize) -> f64 {
        STEPS.get(step).map_or(0.0, |s| s.2 * self.minutes as f64 * 60.0)
    }

    /// The drill for now; None when it's all done.
    pub fn drill(&self) -> Option<&'static str> {
        STEPS.get(self.step).map(|s| s.0)
    }

    /// Each frame. `busy`: practicing (time stands still otherwise); `between`: a good moment to
    /// move on, not in the middle of an answer. True when the last step just ended.
    pub fn tick(&mut self, now: f64, busy: bool, between: bool) -> bool {
        let dt = (now - self.last).clamp(0.0, 1.0);
        self.last = now;
        if self.drill().is_none() {
            return false;
        }
        if busy {
            self.left -= dt;
        }
        if self.left <= 0.0 && between {
            return self.next();
        }
        false
    }

    /// On to the next step. True when that was the last one.
    pub fn next(&mut self) -> bool {
        self.step += 1;
        self.left = self.length(self.step);
        self.step == STEPS.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_in_order() {
        let mut d = Daily::new(10, 0.0);
        let (mut t, mut seen, mut ended) = (0.0, vec![], 0);
        while t < 700.0 {
            t += 0.5;
            if d.drill().is_some() && seen.last() != Some(&d.step) {
                seen.push(d.step);
            }
            ended += u32::from(d.tick(t, true, true));
        }
        assert_eq!((seen, ended, d.drill()), (vec![0, 1, 2], 1, None));
        let mut d = Daily::new(10, 0.0);
        d.tick(0.5, false, true);
        assert_eq!(d.left, 210.0, "waiting doesn't use up the time");
        d.left = 0.1;
        assert!(!d.tick(1.0, true, false) && d.step == 0, "not in the middle of an answer");
    }
}
