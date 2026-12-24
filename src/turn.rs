//! Who counts a wheel turn near Windows' own speaker icon. The mouse
//! hook there keeps the turn from Windows, but Raw Input tells of it all
//! the same, and may be handled after the cursor has moved on. Goes by
//! where the cursor was when the wheel turned. Pure logic, tested on any
//! OS.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Area {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Area {
    /// The point in here nearest to the given one.
    pub fn nearest(&self, x: i32, y: i32) -> (i32, i32) {
        (x.min(self.right - 1).max(self.left), y.min(self.bottom - 1).max(self.top))
    }

    /// This area moved as little as it takes to lie within `outer`.
    pub fn moved_into(&self, outer: Area) -> Area {
        let x = (outer.right - self.right).min(0).max(outer.left - self.left);
        let y = (outer.bottom - self.bottom).min(0).max(outer.top - self.top);
        Area { left: self.left + x, top: self.top + y, right: self.right + x, bottom: self.bottom + y }
    }

    fn contains(&self, x: i32, y: i32) -> bool {
        (self.left..self.right).contains(&x) && (self.top..self.bottom).contains(&y)
    }
}

/// Where the wheel turned.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Place {
    Elsewhere,
    Taskbar,
    Icon,
}

/// The place of the point on a taskbar at `bar`. The icon is measured
/// from the taskbar's corner.
pub fn place(bar: Area, icon: Option<Area>, x: i32, y: i32) -> Place {
    if !bar.contains(x, y) {
        Place::Elsewhere
    } else if icon.is_some_and(|i| i.contains(x - bar.left, y - bar.top)) {
        Place::Icon
    } else {
        Place::Taskbar
    }
}

/// Whether the point is on the taskbar at `bar` and at most `margin` away
/// from its icon, measured as for [`place`].
pub fn near(bar: Area, icon: Area, margin: i32, x: i32, y: i32) -> bool {
    let around = Area {
        left: icon.left - margin,
        top: icon.top - margin,
        right: icon.right + margin,
        bottom: icon.bottom + margin,
    };
    bar.contains(x, y) && around.contains(x - bar.left, y - bar.top)
}

/// How long an event may be told of after a later one, in milliseconds.
const LATE_MS: u32 = 2000;

/// Whether an event at `time` is one from just before the cursor left at
/// `left`, by a clock in milliseconds that wraps.
pub fn before_leaving(time: u32, left: u32) -> bool {
    left.wrapping_sub(time) <= LATE_MS
}

/// Tells from the mouse events of Raw Input that the hook is gone, though it
/// was never taken off.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Unseen(Option<u32>);

impl Unseen {
    /// Raw Input told of an event at `time`, with `seen` the last one the
    /// hook saw. Returns whether the hook missed one for [`WAIT_MS`].
    pub fn event(&mut self, time: u32, seen: u32) -> bool {
        let first = *self.0.get_or_insert(time);
        if (seen.wrapping_sub(first) as i32) >= 0 {
            self.0 = Some(time);
            return false;
        }
        let gone = time.wrapping_sub(first) >= WAIT_MS;
        if gone {
            self.0 = None;
        }
        gone
    }
}

/// How long to wait for the hook to tell of a turn Raw Input told of. Well
/// above [`MEASURE_MS`], for which the hook may be busy with it.
pub const WAIT_MS: u32 = 150;

/// How long after a turn without a time of its own the other word of it may
/// come, and how long a turn is kept that the hook did not tell of.
const LOOSE_MS: u32 = 2000;
const KEEP_MS: u32 = 10_000;
/// The most turns kept, for when Raw Input never tells of what the hook did.
const MOST: usize = 1024;

/// A wheel turn as Raw Input or the hook tells of it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Turn {
    pub time: u32,
    pub delta: i32,
    /// Where the cursor was, None when that is not known yet.
    pub at: Option<(i32, i32)>,
    /// Whether the hook was there.
    pub hooked: bool,
    /// Whether a program made it, which may give it any time, or for Raw
    /// Input whether it came from no device.
    pub made: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum State {
    /// Raw Input told of it, the hook did not yet.
    Waiting,
    /// Decided without the hook; whether it was counted.
    Settled(bool),
    /// The hook told of it, Raw Input did not yet.
    Hook,
}

#[derive(Clone, Copy, Debug)]
struct Entry {
    turn: Turn,
    state: State,
    /// Whether the hook may tell of it at another time than its own. Not of
    /// one decided at once: it was too far away for the hook.
    loose: bool,
    /// When it was told of here, not when it happened: this program may be
    /// far behind.
    since: u32,
}

/// Turns that Raw Input and the hook may both tell of, in any order. What
/// the hook tells of goes by the hook, which knows where the cursor was
/// and whether Windows got the turn. Both have the same time for a turn,
/// but for one that a program made.
#[derive(Default, Debug)]
pub struct Turns(Vec<Entry>);

impl Turns {
    fn add(&mut self, turn: Turn, state: State, now: u32) {
        let loose = turn.made && !matches!(state, State::Settled(_));
        self.0.retain(|e| !matches!(e.state, State::Settled(_)) || now.wrapping_sub(e.since) <= KEEP_MS);
        if self.0.len() >= MOST {
            self.0.remove(0);
        }
        self.0.push(Entry { turn, state, loose, since: now });
    }

    /// Takes out what the other side told of `turn`.
    fn take(&mut self, turn: &Turn, now: u32, other: impl Fn(State) -> bool) -> Option<State> {
        let same = |e: &Entry| e.turn.delta == turn.delta && other(e.state);
        let loose = |e: &Entry| {
            same(e) && turn.made && e.loose && now.wrapping_sub(e.since) <= LOOSE_MS
        };
        let find = |fits: &dyn Fn(&Entry) -> bool| self.0.iter().position(fits);
        let i = find(&|e| same(e) && e.turn.time == turn.time)
            .or_else(|| find(&|e| loose(e) && !matches!(e.state, State::Settled(_))))
            .or_else(|| find(&loose))?;
        Some(self.0.remove(i).state)
    }

    /// Raw Input told of `turn` at `now`. False when the hook already did.
    /// Otherwise [`Turns::due`] has it in [`WAIT_MS`] if it is to `wait` for
    /// the hook, and if not, it is to be decided now.
    pub fn raw(&mut self, turn: Turn, now: u32, wait: bool) -> bool {
        let new = self.take(&turn, now, |s| s == State::Hook).is_none();
        if new {
            self.add(turn, if wait { State::Waiting } else { State::Settled(false) }, now);
        }
        new
    }

    /// The hook told of a turn that counts or not. Returns whether to
    /// count it now.
    pub fn hook(&mut self, turn: Turn, now: u32, counts: bool) -> bool {
        match self.take(&turn, now, |s| s != State::Hook) {
            Some(State::Settled(counted)) => counts && !counted,
            Some(_) => counts,
            None => {
                self.add(turn, State::Hook, now);
                counts
            }
        }
    }

    /// The cursor was at this point after all turns up to now.
    pub fn cursor_was(&mut self, x: i32, y: i32) {
        for entry in &mut self.0 {
            entry.turn.at.get_or_insert((x, y));
        }
    }

    /// The next turn the hook did not tell of in time. Whether it counted
    /// goes to [`Turns::settle`].
    pub fn due(&mut self, now: u32) -> Option<Turn> {
        let late = |e: &&mut Entry| e.state == State::Waiting && now.wrapping_sub(e.since) >= WAIT_MS;
        let entry = self.0.iter_mut().find(late)?;
        entry.state = State::Settled(false);
        Some(entry.turn)
    }

    /// Remembers whether a turn decided without the hook counted, for when
    /// the hook tells of it late.
    pub fn settle(&mut self, turn: &Turn, counted: bool) {
        if let Some(e) = self.0.iter_mut().rev().find(|e| e.turn == *turn && e.state == State::Settled(false)) {
            e.state = State::Settled(counted);
        }
    }

    pub fn waiting(&self) -> bool {
        self.0.iter().any(|e| e.state == State::Waiting)
    }
}

/// The icon's area from the taskbar's corner, by where the taskbar was
/// before and after the icon was measured. None while the taskbar moves,
/// or did and the icon was told of late.
pub fn on_bar(before: Area, icon: Area, after: Area) -> Option<Area> {
    let icon = Area {
        left: icon.left - after.left,
        top: icon.top - after.top,
        right: icon.right - after.left,
        bottom: icon.bottom - after.top,
    };
    let (width, height) = (after.right - after.left, after.bottom - after.top);
    let within = icon.left >= -ROUNDING
        && icon.top >= -ROUNDING
        && icon.right <= width + ROUNDING
        && icon.bottom <= height + ROUNDING;
    (before == after && within).then_some(icon)
}

/// How far beyond the taskbar's edges an icon may be measured, in pixels:
/// both are rounded at scales such as 125%.
const ROUNDING: i32 = 3;

/// The most seconds between two searches for the icon.
const MOST_LOOK_S: u32 = 64;

/// How many seconds to wait with the next search for the icon after one
/// that waited `last`.
pub fn look_later(last: u32) -> u32 {
    (last * 2).clamp(1, MOST_LOOK_S)
}

/// How many times to look for the icon again soon, once it was found or a
/// taskbar did not answer.
const FEW_SEARCHES: u32 = 5;

/// How many times to look for the icon again soon, with `left` until now:
/// after a search that `found` it, or `failed` as a taskbar did not answer.
/// Only one that was `asked` for starts them anew.
pub fn searches_left(left: u32, found: bool, failed: bool, asked: bool) -> u32 {
    let left = if failed && asked { left.max(FEW_SEARCHES) } else { left.saturating_sub(1) };
    if found { left.min(FEW_SEARCHES) } else { left }
}

/// How many of those come at once after another, with `left` until now: after
/// one that was `asked` for as the cursor came to a taskbar still `hidden`.
pub fn quick_left(left: u32, hidden: bool, asked: bool) -> u32 {
    match (hidden, asked) {
        (false, _) => 0,
        (true, true) => FEW_SEARCHES,
        (true, false) => left.saturating_sub(1),
    }
}

/// Asks for a measurement. The answer sent there is whether it is known
/// from it where all icons are.
pub type Asked = Option<Sender<bool>>;

/// Measures for all that asked until then at once, until nobody can ask.
pub fn answer(asked: &Receiver<Asked>, mut measure: impl FnMut() -> bool) {
    while let Ok(first) = asked.recv() {
        let all: Vec<Asked> = std::iter::once(first).chain(asked.try_iter()).collect();
        let known = measure();
        for answer in all.into_iter().flatten() {
            let _ = answer.send(known);
        }
    }
}

/// The longest the hook waits for the icon to be measured, which takes
/// about a millisecond unless Explorer is busy.
const MEASURE_MS: u32 = 50;

/// How long the hook may wait for a measurement for an event `age` ms old,
/// when Windows waits `patience` ms for the hook. None when it is late.
pub fn measure_wait(age: u32, patience: u32) -> Option<Duration> {
    let ms = MEASURE_MS.min(patience / 6).min((patience / 2).saturating_sub(age));
    (ms > 0).then(|| Duration::from_millis(ms.into()))
}

/// Has the icon measured for the hook.
pub struct Measurer {
    ask: Sender<Asked>,
    /// Where the answer comes that did not in time.
    owed: Option<Receiver<bool>>,
}

impl Measurer {
    pub fn new(ask: Sender<Asked>) -> Self {
        Self { ask, owed: None }
    }

    /// Whether a measurement begun after this call told within `wait` where
    /// the icon is. Does not wait while an earlier one is not done.
    pub fn measured(&mut self, wait: Duration) -> bool {
        if self.owed.as_ref().is_some_and(|o| o.try_recv() == Err(TryRecvError::Empty)) {
            return false;
        }
        self.owed = None;
        let (answer, answered) = channel();
        if self.ask.send(Some(answer)).is_err() {
            return false;
        }
        match answered.recv_timeout(wait) {
            Ok(known) => known,
            Err(RecvTimeoutError::Timeout) => {
                self.owed = Some(answered);
                false
            }
            Err(RecvTimeoutError::Disconnected) => false,
        }
    }
}

/// How long a turn the hook saw may lie with the window's thread before
/// that counts as stuck, in milliseconds.
const STUCK_MS: u32 = 1000;

/// Whether the thread that counts is stuck, with the first turn it did not
/// take yet told of at `first`.
pub fn stuck(first: Option<u32>, now: u32) -> bool {
    first.is_some_and(|t| now.wrapping_sub(t) > STUCK_MS)
}

/// How long the icon may well come back to where it was, in milliseconds.
/// It does when another icon beside it only shows for a while.
const BACK_MS: u32 = 60_000;

/// Where the icons were before they moved, each on its taskbar.
pub struct Places(Vec<(isize, Area, u32)>);

impl Places {
    pub const fn new() -> Self {
        Self(Vec::new())
    }

    /// The icon of a taskbar is no longer there.
    pub fn left(&mut self, bar: isize, icon: Area, now: u32) {
        self.0.retain(|&(b, i, t)| (b, i) != (bar, icon) && now.wrapping_sub(t) <= BACK_MS);
        self.0.push((bar, icon, now));
    }

    /// Where the icon of a taskbar was not long ago.
    pub fn of(&self, bar: isize, now: u32) -> impl Iterator<Item = Area> {
        let lately = self.0.iter().filter(move |p| p.0 == bar && now.wrapping_sub(p.2) <= BACK_MS);
        lately.map(|p| p.1)
    }
}

/// Where a turn goes that the hook saw.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Went {
    /// Nowhere: the hook keeps it from Windows.
    Kept,
    /// To Windows, which changes the volume for it.
    ToIcon,
    /// To the taskbar next to the icon.
    Beside,
    /// To what else is there.
    On,
    /// Nowhere, wherever the cursor was: the keys set for the wheel are held.
    /// Not by [`Sight::went`].
    #[cfg_attr(not(windows), allow(dead_code))]
    Taken,
}

/// What the hook knows of a turn.
#[derive(Clone, Copy, Debug)]
pub struct Sight {
    /// On the taskbar, on the icon or next to it.
    pub near: bool,
    /// On the icon, by where that was last measured.
    pub icon: bool,
    /// Whether that was just now.
    pub measured: bool,
    /// Where the icon was not long ago, by [`Places`].
    pub was: bool,
    /// Whether Windows no longer waits for the hook, or nobody counts what
    /// the hook keeps.
    pub late: bool,
}

impl Sight {
    /// Next to the icon it is only kept when the icon may be there by now,
    /// or by the time Windows gets it.
    pub fn went(self) -> Went {
        match self {
            Self { near: false, .. } => Went::On,
            Self { late: false, icon, measured, was, .. } if icon || was || !measured => Went::Kept,
            Self { icon: true, .. } => Went::ToIcon,
            _ => Went::Beside,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering::SeqCst};

    use super::*;

    const BAR: Area = Area { left: 100, top: 752, right: 1380, bottom: 800 };
    const ICON: Area = Area { left: 1138, top: 0, right: 1166, bottom: 48 };

    #[test]
    fn places() {
        let at = |x, y| place(BAR, Some(ICON), x, y);
        assert_eq!(at(1238, 752), Place::Icon);
        assert_eq!(at(1265, 799), Place::Icon);
        assert_eq!(at(1237, 776), Place::Taskbar);
        assert_eq!(at(1266, 776), Place::Taskbar);
        assert_eq!(at(1250, 751), Place::Elsewhere);
        assert_eq!(at(1250, 800), Place::Elsewhere);
        assert_eq!(place(BAR, None, 1250, 776), Place::Taskbar);
    }

    #[test]
    fn near_the_icon() {
        let at = |x, y| near(BAR, ICON, 24, x, y);
        assert!(at(1238, 776));
        assert!(at(1238 - 24, 776));
        assert!(!at(1238 - 25, 776));
        assert!(at(1265 + 24, 776));
        assert!(!at(1265 + 25, 776));
        // Never beyond the taskbar.
        assert!(!at(1250, 751));
    }

    #[test]
    fn hidden_taskbar() {
        let screen = Area { left: 0, top: 0, right: 1920, bottom: 1080 };
        let shown = Area { left: 0, top: 1032, right: 1920, bottom: 1080 };
        assert_eq!(shown.moved_into(screen), shown);
        let hidden = Area { left: 0, top: 1078, right: 1920, bottom: 1126 };
        assert_eq!(hidden.moved_into(screen), shown);
        let above = Area { left: 0, top: -46, right: 1920, bottom: 2 };
        assert_eq!(above.moved_into(screen), Area { left: 0, top: 0, right: 1920, bottom: 48 });
    }

    #[test]
    fn before_the_cursor_left() {
        assert!(!before_leaving(5, 4));
        assert!(before_leaving(4, 4));
        assert!(before_leaving(4, 5));
        assert!(before_leaving(u32::MAX - 2, 3));
        assert!(!before_leaving(3, u32::MAX - 2));
        // Left long ago, also more than half the clock's range.
        assert!(!before_leaving(1 << 31, 0));
        assert!(!before_leaving((1 << 31) + 5000, 0));
        assert!(!before_leaving(u32::MAX - LATE_MS, 0));
    }

    #[test]
    fn a_hook_that_is_gone() {
        // Every event seen, told of just before or after.
        let mut unseen = Unseen::default();
        for i in 0..20 {
            assert!(!unseen.event(100 + 12 * i, 100 + 12 * i - 12 * (i % 2)));
        }
        // None seen since 95, across the end of the clock too.
        for start in [100, u32::MAX - 20] {
            let mut unseen = Unseen::default();
            let step = WAIT_MS / 5;
            let gone = (0..6).map(|i| unseen.event(start.wrapping_add(step * i), start - 5)).collect::<Vec<_>>();
            assert_eq!(gone, [false, false, false, false, false, true]);
            // From anew after that.
            assert!(!unseen.event(start.wrapping_add(step * 6), start - 5));
        }
    }

    #[test]
    fn stays_on_the_screen() {
        let screen = Area { left: -1920, top: 0, right: 0, bottom: 1080 };
        assert_eq!(screen.nearest(-5, 1079 + 9), (-5, 1079));
        assert_eq!(screen.nearest(3, -4), (-1, 0));
        assert_eq!(screen.nearest(-1921, 500), (-1920, 500));
        assert_eq!(screen.nearest(-700, 500), (-700, 500));
    }

    fn turn(time: u32, delta: i32) -> Turn {
        Turn { time, delta, at: Some((1250, 776)), hooked: true, made: false }
    }

    #[test]
    fn the_hook_decides() {
        for (counts, delta) in [(true, 120), (false, -120)] {
            let mut turns = Turns::default();
            assert!(turns.raw(turn(100, delta), 100, true));
            assert_eq!(turns.hook(turn(100, delta), 100, counts), counts);
            assert!(!turns.waiting());
            assert_eq!(turns.due(1000), None);
            // The hook first.
            assert_eq!(turns.hook(turn(200, delta), 200, counts), counts);
            assert!(!turns.raw(turn(200, delta), 200, true));
            assert_eq!(turns.due(1000), None);
        }
    }

    #[test]
    fn turns_at_one_time() {
        let mut turns = Turns::default();
        assert!(turns.raw(turn(100, 120), 100, true));
        assert!(turns.raw(turn(100, 120), 100, true));
        assert!(turns.raw(turn(100, -120), 100, true));
        assert!(turns.hook(turn(100, 120), 100, true));
        assert!(turns.hook(turn(100, -120), 100, true));
        assert_eq!(turns.due(99 + WAIT_MS), None);
        assert_eq!(turns.due(100 + WAIT_MS), Some(turn(100, 120)));
        assert_eq!(turns.due(100 + WAIT_MS), None);
    }

    #[test]
    fn a_hook_that_tells_late() {
        for (raw, hook, now) in
            [(true, true, false), (true, false, false), (false, true, true), (false, false, false)]
        {
            let mut turns = Turns::default();
            assert!(turns.raw(turn(u32::MAX, 120), u32::MAX, true));
            assert_eq!(turns.due(WAIT_MS - 2), None);
            assert_eq!(turns.due(WAIT_MS - 1), Some(turn(u32::MAX, 120)));
            turns.settle(&turn(u32::MAX, 120), raw);
            assert_eq!(turns.hook(turn(u32::MAX, 120), u32::MAX, hook), now);
        }
    }

    #[test]
    fn known_later_where() {
        let mut turns = Turns::default();
        assert!(turns.raw(Turn { at: None, ..turn(100, 120) }, 100, true));
        assert!(turns.raw(turn(108, 120), 108, true));
        turns.cursor_was(7, 8);
        turns.cursor_was(9, 9);
        assert_eq!(turns.due(108 + WAIT_MS).unwrap().at, Some((7, 8)));
        assert_eq!(turns.due(108 + WAIT_MS).unwrap().at, Some((1250, 776)));
    }

    #[test]
    fn far_behind() {
        // Told of together after a stall, though far apart when they turned.
        let mut turns = Turns::default();
        for time in [100, 5100, 60_100] {
            assert!(turns.hook(turn(time, 120), 70_000, true));
        }
        for time in [100, 5100, 60_100] {
            assert!(!turns.raw(turn(time, 120), 95_000, true));
        }
        assert!(!turns.waiting());
        assert!(turns.0.is_empty());
    }

    #[test]
    fn decided_at_once() {
        // The hook told of it before it went, or tells of it only after.
        let mut turns = Turns::default();
        assert!(turns.hook(turn(100, 120), 100, true));
        assert!(!turns.raw(turn(100, 120), 100, false));
        for counted in [true, false] {
            assert!(turns.raw(turn(200, 120), 200, false));
            turns.settle(&turn(200, 120), counted);
            assert!(!turns.waiting());
            assert_eq!(turns.hook(turn(200, 120), 210, true), !counted);
        }
    }

    #[test]
    fn made_by_a_program() {
        let made = |time| Turn { made: true, ..turn(time, 120) };
        // Any time, and the same one for each.
        for (raw, hook) in [(5000, 1), (1, 5000), (7, 7)] {
            let mut turns = Turns::default();
            for now in [5000, 5100] {
                assert!(turns.raw(made(raw), now, true));
                assert!(turns.hook(made(hook), now, true));
                assert!(turns.hook(made(hook), now + 50, true));
                assert!(!turns.raw(made(raw), now + 50, true));
            }
            assert!(turns.0.is_empty());
        }
        // Not for one of a mouse, nor for one long ago.
        let mut turns = Turns::default();
        assert!(turns.hook(made(1), 5000, true));
        assert!(turns.raw(turn(5000, 120), 5000, true));
        assert!(turns.raw(made(9000), 9000, true));
        // One still open goes before one that was decided.
        let mut turns = Turns::default();
        assert!(turns.raw(made(10), 10, false));
        turns.settle(&made(10), true);
        assert!(turns.raw(made(500), 500, true));
        assert!(turns.hook(made(1), 500, true));
        assert!(!turns.waiting());
    }

    #[test]
    fn made_elsewhere_just_before() {
        let made = |time| Turn { made: true, ..turn(time, 120) };
        let mut turns = Turns::default();
        // Far from the icon, so not one the hook will tell of.
        for time in [100, 200] {
            assert!(turns.raw(made(time), time, false));
            turns.settle(&made(time), false);
        }
        // Then next to the icon: one count each.
        for time in [900, 1000] {
            assert!(turns.hook(made(time), time, true));
            assert!(!turns.raw(made(time), time, true));
        }
    }

    #[test]
    fn does_not_grow() {
        let mut turns = Turns::default();
        for i in 0..5000 {
            assert!(turns.raw(turn(i * 100, 120), i * 100, false));
        }
        assert_eq!(turns.0.len() as u32, KEEP_MS / 100 + 1);
        for i in 0..5000 {
            assert!(turns.hook(turn(i, -120), 500_000, true));
        }
        assert_eq!(turns.0.len(), MOST);
    }

    #[test]
    fn an_icon_measured_while_the_taskbar_slides_is_not_taken() {
        let hidden = Area { top: 798, bottom: 846, ..BAR };
        let icon = Area { left: 1238, top: 752, right: 1266, bottom: 800 };
        let low = Area { top: 798, bottom: 846, ..icon };
        assert_eq!(on_bar(BAR, icon, BAR), Some(ICON));
        assert_eq!(on_bar(hidden, low, hidden), Some(ICON));
        assert_eq!(on_bar(hidden, icon, BAR), None);
        assert_eq!(on_bar(BAR, icon, hidden), None);
        // Both reads of the taskbar after it moved, the icon's place not yet.
        assert_eq!(on_bar(hidden, icon, hidden), None);
        assert_eq!(on_bar(BAR, low, BAR), None);
    }

    #[test]
    fn searches_get_rarer() {
        let mut s = 0;
        let all: Vec<u32> = (0..9).map(|_| { s = look_later(s); s }).collect();
        assert_eq!(all, [1, 2, 4, 8, 16, 32, 64, 64, 64]);
    }

    #[test]
    fn an_icon_a_pixel_off_by_rounding_is_taken() {
        let icon = Area { left: 1238, top: 751, right: 1266, bottom: 801 };
        assert_eq!(on_bar(BAR, icon, BAR), Some(Area { top: -1, bottom: 49, ..ICON }));
        let edge = Area { left: 1352, top: 752, right: 1382, bottom: 800 };
        assert!(on_bar(BAR, edge, BAR).is_some());
        assert_eq!(on_bar(BAR, Area { top: 748, ..icon }, BAR), None);
    }

    #[test]
    fn a_taskbar_that_does_not_answer_is_asked_a_few_times() {
        let mut left = searches_left(0, false, true, true);
        let mut again = 0;
        while left > 0 {
            left = searches_left(left, false, true, false);
            again += 1;
        }
        assert_eq!(again, FEW_SEARCHES);
        // As before when it does: none after one asked for, and few once
        // found on a taskbar that starts.
        assert_eq!(searches_left(0, true, false, true), 0);
        assert_eq!(searches_left(20, true, false, true), FEW_SEARCHES);
        assert_eq!(searches_left(20, false, false, true), 19);
        assert_eq!(searches_left(20, false, true, true), 20);
    }

    #[test]
    fn a_measurement_is_begun_after_it_was_asked_for() {
        let (ask, asked) = channel();
        let place = Arc::new(AtomicU32::new(1138));
        let known = Arc::new(AtomicU32::new(0));
        let (from, to) = (place.clone(), known.clone());
        let thread = std::thread::spawn(move || {
            answer(&asked, || {
                to.store(from.load(SeqCst), SeqCst);
                from.load(SeqCst) != 0
            })
        });
        let mut measurer = Measurer::new(ask);
        for at in [1138, 1162] {
            place.store(at, SeqCst);
            assert!(measurer.measured(Duration::from_secs(10)));
            assert_eq!(known.load(SeqCst), at);
        }
        place.store(0, SeqCst);
        assert!(!measurer.measured(Duration::from_secs(10)));
        drop(measurer);
        thread.join().unwrap();
    }

    #[test]
    fn one_measurement_answers_all_that_wait() {
        let (ask, asked) = channel();
        let (answer_to, answered) = channel();
        for _ in 0..3 {
            ask.send(Some(answer_to.clone())).unwrap();
        }
        ask.send(None).unwrap();
        drop((ask, answer_to));
        let mut times = 0;
        answer(&asked, || {
            times += 1;
            true
        });
        assert_eq!((times, answered.iter().count()), (1, 3));
    }

    #[test]
    fn a_slow_measurement_is_waited_for_once() {
        let (ask, asked) = channel();
        let mut measurer = Measurer::new(ask);
        assert!(!measurer.measured(Duration::from_millis(1)));
        // Would not come back for long if it waited.
        for _ in 0..3 {
            assert!(!measurer.measured(Duration::from_secs(3600)));
        }
        let all: Vec<Asked> = asked.try_iter().collect();
        assert_eq!(all.len(), 1);
        // The late answer is not taken for one to the next question.
        all[0].as_ref().unwrap().send(true).unwrap();
        assert!(!measurer.measured(Duration::from_millis(1)));
        assert_eq!(asked.try_iter().count(), 1);
        drop(asked);
        assert!(!measurer.measured(Duration::from_secs(3600)));
    }

    #[test]
    fn the_wait_leaves_windows_patience() {
        let ms = |age, patience| measure_wait(age, patience).map_or(0, |d| d.as_millis());
        assert_eq!([0, 100, 130, 149, 150, 400].map(|age| ms(age, 300)), [50, 50, 20, 1, 0, 0]);
        assert_eq!((ms(0, 1000), ms(0, 60), ms(0, 0)), (50, 10, 0));
        assert!(WAIT_MS >= 2 * MEASURE_MS);
    }

    #[test]
    fn where_a_turn_goes() {
        let went = |near, icon, measured, late| Sight { near, icon, measured, was: false, late }.went();
        assert_eq!(went(true, true, true, false), Went::Kept);
        assert_eq!(went(true, false, true, false), Went::Beside);
        // The icon may have moved there.
        assert_eq!(went(true, false, false, false), Went::Kept);
        assert_eq!(went(true, true, false, false), Went::Kept);
        for measured in [true, false] {
            assert_eq!(went(true, true, measured, true), Went::ToIcon);
            assert_eq!(went(true, false, measured, true), Went::Beside);
            // Under another window.
            assert_eq!(went(false, true, measured, false), Went::On);
        }
        // The icon may be back there by the time Windows gets the turn.
        let was = Sight { near: true, icon: false, measured: true, was: true, late: false };
        assert_eq!(was.went(), Went::Kept);
        assert_eq!(Sight { late: true, ..was }.went(), Went::Beside);
        assert_eq!(Sight { near: false, ..was }.went(), Went::On);
    }

    #[test]
    fn quick_searches_end() {
        let mut left = quick_left(0, true, true);
        let mut times = 0;
        while left > 0 {
            times += 1;
            left = quick_left(left, true, false);
        }
        assert_eq!(times, FEW_SEARCHES);
        assert_eq!(quick_left(3, false, true), 0);
        assert_eq!(quick_left(3, false, false), 0);
        assert_eq!(quick_left(0, true, false), 0);
    }

    #[test]
    fn places_the_icon_left_are_kept_for_a_while() {
        let other = Area { left: ICON.left - 24, right: ICON.right - 24, ..ICON };
        let of = |p: &Places, bar, now| p.of(bar, now).collect::<Vec<_>>();
        let mut p = Places::new();
        let start = u32::MAX - 5;
        p.left(1, ICON, start);
        p.left(2, other, start);
        assert_eq!(of(&p, 1, start.wrapping_add(BACK_MS)), [ICON]);
        assert_eq!(of(&p, 1, start.wrapping_add(BACK_MS + 1)), []);
        assert_eq!(of(&p, 3, start), []);
        p.left(1, other, start.wrapping_add(10));
        p.left(1, ICON, start.wrapping_add(20));
        assert_eq!(of(&p, 1, start.wrapping_add(20)), [other, ICON]);
        p.left(1, other, start.wrapping_add(BACK_MS * 2));
        assert_eq!(p.0.len(), 1);
    }

    #[test]
    fn a_window_that_takes_no_turns_is_stuck() {
        assert!(!stuck(None, 5000));
        assert!(!stuck(Some(4000), 5000));
        assert!(stuck(Some(3999), 5000));
        assert!(!stuck(Some(u32::MAX - 10), 500));
        assert!(stuck(Some(u32::MAX - 10), 1500));
    }
}
