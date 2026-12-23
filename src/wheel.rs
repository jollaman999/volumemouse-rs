//! Turning wheel deltas and slider positions into volume levels. Pure arithmetic, tested on any OS.

/// One notch of a standard mouse wheel (WHEEL_DELTA).
pub const NOTCH: i32 = 120;

/// Adds up wheel deltas until they make whole notches. High-resolution
/// wheels send deltas smaller than [`NOTCH`]; they count once they add up.
#[derive(Default, Debug)]
pub struct Accum {
    rest: i32,
}

impl Accum {
    /// Adds `delta` and returns the whole notches it completes, positive
    /// for up. Turning the other way drops what was left of the old way.
    pub fn feed(&mut self, delta: i32) -> i32 {
        if delta == 0 {
            return 0;
        }
        if self.rest != 0 && (self.rest > 0) != (delta > 0) {
            self.rest = 0;
        }
        self.rest += delta;
        let notches = self.rest / NOTCH;
        self.rest -= notches * NOTCH;
        notches
    }

    /// Forgets a partial notch, as when the wheel turned off the taskbar.
    pub fn reset(&mut self) {
        self.rest = 0;
    }
}

/// The level after `notches` steps of `step` percent from `level` (0.0 to
/// 1.0). Works in whole percents, so repeated steps do not drift.
pub fn next_level(level: f32, notches: i32, step: u32) -> f32 {
    let now = (level.clamp(0.0, 1.0) * 100.0).round() as i64;
    let to = (now + i64::from(notches) * i64::from(step)).clamp(0, 100);
    to as f32 / 100.0
}

/// A level as the whole percent shown to the user.
pub fn percent(level: f32) -> u32 {
    (level.clamp(0.0, 1.0) * 100.0).round() as u32
}

/// `to` kept to the highest percent this program raises the volume to. A
/// volume already above `max` is not raised further, and can be lowered.
pub fn capped(now: u32, to: u32, max: u32) -> u32 {
    if to > now { to.min(max).max(now) } else { to }
}

/// The mute, and whether reaching 0 put it on rather than the user.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Mute {
    pub on: bool,
    pub by_zero: bool,
}

/// The mute after the volume went from percent `from` to `to`, raised when
/// `up`. Reaching 0 mutes, and going up from there takes that mute off
/// again. Going up takes the user's own mute off only without `keep`.
pub fn next_mute(mute: Mute, from: u32, to: u32, up: bool, keep: bool) -> Mute {
    // Raised or unmuted elsewhere since: no longer the mute of reaching 0.
    let by_zero = mute.by_zero && mute.on && from == 0;
    if up {
        let on = mute.on && keep && !by_zero;
        Mute { on, by_zero: false }
    } else if to == 0 {
        Mute { on: true, by_zero: by_zero || !mute.on }
    } else {
        Mute { on: mute.on, by_zero }
    }
}

/// The output devices whose mute came from the volume reaching 0, by id.
#[derive(Default, Debug)]
pub struct ZeroMutes<I>(Vec<I>);

impl<I: Clone + PartialEq> ZeroMutes<I> {
    pub fn has(&self, id: &I) -> bool {
        self.0.contains(id)
    }

    pub fn ids(&self) -> &[I] {
        &self.0
    }

    pub fn set(&mut self, id: &I, by_zero: bool) {
        self.0.retain(|i| i != id);
        if by_zero {
            self.0.push(id.clone());
        }
    }
}

/// The whole percent at `x` on a slider from `left` to `right`; 0 or 100
/// beyond its ends.
pub fn percent_at(x: i32, left: i32, right: i32) -> u32 {
    if right <= left {
        return 0;
    }
    percent((x - left) as f32 / (right - left) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_notches() {
        let mut a = Accum::default();
        assert_eq!(a.feed(120), 1);
        assert_eq!(a.feed(-240), -2);
        assert_eq!(a.feed(360), 3);
    }

    #[test]
    fn partial_deltas_add_up() {
        let mut a = Accum::default();
        assert_eq!(a.feed(40), 0);
        assert_eq!(a.feed(40), 0);
        assert_eq!(a.feed(40), 1);
        assert_eq!(a.feed(100), 0);
        assert_eq!(a.feed(100), 1);
    }

    #[test]
    fn reversing_drops_the_rest() {
        let mut a = Accum::default();
        assert_eq!(a.feed(100), 0);
        assert_eq!(a.feed(-60), 0);
        assert_eq!(a.feed(-60), -1);
    }

    #[test]
    fn reset_drops_the_rest() {
        let mut a = Accum::default();
        a.feed(100);
        a.reset();
        assert_eq!(a.feed(100), 0);
    }

    #[test]
    fn levels() {
        assert_eq!(next_level(0.50, 1, 2), 0.52);
        assert_eq!(next_level(0.50, -3, 2), 0.44);
        assert_eq!(next_level(0.99, 1, 2), 1.0);
        assert_eq!(next_level(0.01, -1, 2), 0.0);
        // A level set elsewhere between percents rounds first.
        assert_eq!(next_level(0.4249, 1, 5), 0.47);
    }

    #[test]
    fn slider_positions() {
        assert_eq!(percent_at(46, 46, 170), 0);
        assert_eq!(percent_at(108, 46, 170), 50);
        assert_eq!(percent_at(170, 46, 170), 100);
        // Dragged past the ends, also off the window.
        assert_eq!(percent_at(-500, 46, 170), 0);
        assert_eq!(percent_at(5000, 46, 170), 100);
        assert_eq!(percent_at(10, 10, 10), 0);
    }

    #[test]
    fn mute_at_zero() {
        let off = Mute::default();
        let user = Mute { on: true, by_zero: false };
        let zero = Mute { on: true, by_zero: true };
        for keep in [true, false] {
            assert_eq!(next_mute(off, 2, 0, false, keep), zero);
            assert_eq!(next_mute(zero, 0, 0, false, keep), zero);
            assert_eq!(next_mute(zero, 0, 2, true, keep), off);
            assert_eq!(next_mute(off, 4, 2, false, keep), off);
            assert_eq!(next_mute(off, 2, 4, true, keep), off);
            // Muted by the user before it reached 0.
            assert_eq!(next_mute(user, 2, 0, false, keep), user);
        }
        assert_eq!(next_mute(user, 0, 2, true, true), user);
        assert_eq!(next_mute(user, 0, 2, true, false), off);
        assert_eq!(next_mute(user, 100, 100, true, false), off);
        // Raised elsewhere while muted: from then on the user's mute.
        assert_eq!(next_mute(zero, 30, 32, true, true), user);
    }

    #[test]
    fn maximum() {
        assert_eq!(capped(48, 53, 50), 50);
        assert_eq!(capped(50, 52, 50), 50);
        assert_eq!(capped(40, 45, 50), 45);
        assert_eq!(capped(40, 35, 50), 35);
        // Set higher elsewhere: kept until it is lowered.
        assert_eq!(capped(80, 82, 50), 80);
        assert_eq!(capped(80, 100, 50), 80);
        assert_eq!(capped(80, 75, 50), 75);
        assert_eq!(capped(98, 103, 100), 100);
    }

    #[test]
    fn mute_at_zero_is_kept_by_device() {
        let mut zero = ZeroMutes::default();
        let mut turn = |id: char, on: bool, from: u32, to: u32| {
            let next = next_mute(Mute { on, by_zero: zero.has(&id) }, from, to, to > from, true);
            zero.set(&id, next.by_zero);
            next.on
        };
        assert!(turn('a', false, 2, 0));
        // Muted by the user, at 0 as well.
        assert!(turn('b', true, 0, 2));
        assert!(!turn('a', true, 0, 2));
        assert!(turn('b', true, 2, 4));
        // And no longer by zero once it went up.
        assert!(turn('a', true, 0, 2));
        assert!(turn('c', false, 2, 0));
        assert_eq!(zero.ids(), ['c']);
    }

    #[test]
    fn no_drift() {
        let mut l = 0.0;
        for _ in 0..50 {
            l = next_level(l, 1, 2);
        }
        assert_eq!(percent(l), 100);
        for _ in 0..25 {
            l = next_level(l, -1, 2);
        }
        assert_eq!(percent(l), 50);
    }
}
