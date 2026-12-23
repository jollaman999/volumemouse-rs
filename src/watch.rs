//! Tells the volume changes Windows makes for a wheel turn from all
//! others. Over its own speaker icon Windows changes the volume for the
//! same turn, before or after this program does, and takes the mute off.
//! Times are in milliseconds as GetMessageTime gives them. Pure logic,
//! tested on any OS.

/// How long after a wheel turn a change by others is taken for Windows'
/// answer to it. It mostly comes within 10 ms, but was seen 600 ms late
/// when the volume had not been used yet.
pub const HOLD_MS: u32 = 500;

/// The volume in whole percent and the mute.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Level {
    pub percent: u32,
    pub muted: bool,
}

#[derive(Debug)]
pub struct Watch {
    /// The level as last set here or heard of.
    now: Level,
    /// The level before the last change by others, and when that came.
    before: Option<(u32, Level)>,
    /// When the wheel last turned over the taskbar.
    turned: Option<u32>,
}

/// Whether `a` is at or after `b`, also once the clock has wrapped.
pub fn since(a: u32, b: u32) -> Option<u32> {
    let ms = a.wrapping_sub(b);
    (ms <= i32::MAX as u32).then_some(ms)
}

impl Watch {
    pub fn new(now: Level) -> Self {
        Self { now, before: None, turned: None }
    }

    fn held(&self, time: u32) -> bool {
        // A change stamped just before the turn was handled counts too.
        self.turned.is_some_and(|t| since(time, t).is_none_or(|ms| ms < HOLD_MS))
    }

    /// The level a wheel turn at `time` starts from: the one before
    /// Windows answered that same turn.
    pub fn turn(&mut self, time: u32) -> Level {
        if !self.held(time)
            && let Some((at, level)) = self.before
            && since(at, time).is_some()
        {
            self.now = level;
        }
        self.before = None;
        self.turned = Some(time);
        self.now
    }

    /// This program set `level`.
    pub fn set(&mut self, level: Level) {
        self.now = level;
        self.before = None;
    }

    /// No wheel turn is being answered any more, as after a click.
    pub fn release(&mut self) {
        self.turned = None;
    }

    /// Something else set `level` at `time`. Returns the level to put
    /// back when that was Windows answering a wheel turn.
    pub fn heard(&mut self, level: Level, time: u32) -> Option<Level> {
        if self.held(time) {
            return Some(self.now);
        }
        // One answer may come in two parts, the mute and the volume.
        if !self.before.is_some_and(|(at, _)| since(time, at).is_some_and(|ms| ms < 30)) {
            self.before = Some((time, self.now));
        }
        self.now = level;
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(percent: u32) -> Level {
        Level { percent, muted: false }
    }

    fn muted(percent: u32) -> Level {
        Level { percent, muted: true }
    }

    #[test]
    fn windows_answers_after() {
        let mut w = Watch::new(on(50));
        assert_eq!(w.turn(1000), on(50));
        w.set(on(52));
        assert_eq!(w.heard(on(54), 1002), Some(on(52)));
        // The next turn goes on from here, not from Windows' level.
        assert_eq!(w.turn(1100), on(52));
    }

    #[test]
    fn windows_answers_first() {
        let mut w = Watch::new(muted(50));
        assert_eq!(w.heard(on(50), 1000), None);
        assert_eq!(w.heard(on(52), 1003), None);
        assert_eq!(w.turn(1000), muted(50));
    }

    #[test]
    fn others_are_left_alone() {
        let mut w = Watch::new(on(50));
        // Set elsewhere before the wheel turned.
        assert_eq!(w.heard(on(30), 1000), None);
        assert_eq!(w.turn(2000), on(30));
        w.set(on(32));
        // And once the turn is over.
        assert_eq!(w.heard(on(70), 2000 + HOLD_MS), None);
        assert_eq!(w.turn(4000), on(70));
        w.release();
        assert_eq!(w.heard(on(10), 4001), None);
    }

    #[test]
    fn clock_wraps() {
        let mut w = Watch::new(on(50));
        w.turn(u32::MAX - 5);
        assert_eq!(w.heard(on(52), 5), Some(on(50)));
        assert_eq!(w.heard(on(52), HOLD_MS), None);
    }
}
