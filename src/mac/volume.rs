//! Changing the volume of output devices that keep it in steps of their
//! own or take a while to show a change. Pure logic, tested on any OS.

use std::collections::BTreeMap;

use super::logic::Key;
use crate::wheel::{self, Mute, ZeroMutes};

/// How long a device's level stays the same before it is taken for settled,
/// in milliseconds. Longer for one seen to answer later.
const QUIET_MS: u64 = 300;
/// How long a device that shows no change at all is waited for. One not
/// shown by then was too small for the device's steps.
const LATEST_MS: u64 = 2000;
/// How long a device that never comes to rest is looked at.
const RESTLESS_MS: u64 = 5000;
/// How far a device's steps may take the level beyond the one asked for.
const COARSEST: f32 = 0.125;
/// Two levels nearer than this are the same.
const SAME: f32 = 0.0005;

/// The output devices. Reading or setting what a device does not have
/// gives None.
pub trait Devices {
    /// The one in use.
    fn output(&self) -> Option<u32>;
    /// A name that stays when the device is unplugged and comes back.
    fn uid(&self, device: u32) -> Option<String>;
    /// 0.0 to 1.0.
    fn volume(&self, device: u32) -> Option<f32>;
    fn set_volume(&self, device: u32, level: f32) -> Option<()>;
    fn muted(&self, device: u32) -> Option<bool>;
    fn set_muted(&self, device: u32, on: bool) -> Option<()>;
    fn can_mute(&self, device: u32) -> bool;
    /// Has [`Devices::unmuted`] tell of the device.
    fn watch_mute(&self, device: u32);
    /// The watched devices that had their mute taken off since the last
    /// call, by anyone and also if they are muted again.
    fn unmuted(&self) -> Vec<u32>;
    /// Milliseconds on a clock that never goes back.
    fn now(&self) -> u64;
}

/// The volume in whole percent and the mute.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Level {
    pub percent: u32,
    pub muted: bool,
}

/// How a change of the volume is limited by the settings.
#[derive(Clone, Copy)]
pub struct Limits {
    pub keep_mute: bool,
    pub max: u32,
}

/// What is known of a device used before.
struct Known {
    /// Its id, until it is unplugged.
    device: u32,
    /// The volume in percent as asked for here or set by others.
    percent: u32,
    /// The level the device last showed. Once settled, any other is one
    /// set by others.
    shown: f32,
    /// What was asked for while the device has not settled.
    asked: Option<Asked>,
    /// What the device settled at for each percent asked for.
    answers: BTreeMap<u32, f32>,
    /// How late the device began to show a change the last time, in
    /// milliseconds.
    late: Option<u64>,
    /// Whether the device was seen to show its answers at once, so that
    /// any other level is by others. Known once it settles after notches
    /// of which it showed the first; before, a change by others can pass
    /// for a late answer, unless a volume key told of it.
    prompt: bool,
    /// The mute asked for and when, until the device shows it.
    mute: Option<(bool, u64)>,
    /// When the last unmuting was asked for.
    unmuted: Option<u64>,
    /// Whether the device never showed the unmuting asked for.
    still_muted: bool,
}

/// The percents asked for since the device last settled.
struct Asked {
    /// When the first and the last one were.
    first: u64,
    last: u64,
    low: u32,
    high: u32,
    up: bool,
    down: bool,
    /// Whether the device showed a change.
    changed: bool,
    /// The level as last read and since when, to see the slowest move.
    read: (f32, u64),
    /// Whether the device showed all of its changes at once.
    at_once: bool,
    /// Whether others changed the volume meanwhile, so that what the device
    /// settles at counts.
    others: bool,
}

impl Known {
    fn new(device: u32, shown: f32) -> Self {
        Self {
            device,
            percent: wheel::percent(shown),
            shown,
            asked: None,
            answers: BTreeMap::new(),
            late: None,
            prompt: false,
            mute: None,
            unmuted: None,
            still_muted: false,
        }
    }

    /// The device was asked for `percent` and shows `level` right after.
    fn ask(&mut self, percent: u32, level: f32, now: u64) {
        let (up, down) = (percent > self.percent, percent < self.percent);
        self.percent = percent;
        if self.prompt {
            self.shown = level;
            return;
        }
        self.asked.take_if(|a| a.others);
        let same = same(level, self.shown);
        // A later notch may be too small for the device's steps.
        let at_once = self.asked.as_ref().map_or(!same, |a| a.at_once);
        let a = self.asked.get_or_insert(Asked {
            first: now,
            last: now,
            low: percent,
            high: percent,
            up,
            down,
            changed: false,
            read: (level, now),
            at_once: false,
            others: false,
        });
        (a.last, a.low, a.high) = (now, a.low.min(percent), a.high.max(percent));
        (a.up, a.down) = (a.up || up, a.down || down);
        self.saw(level, now);
        if let Some(a) = &mut self.asked {
            a.at_once = at_once;
        }
    }

    /// The device shows `level`. Until it settles, levels on the way to
    /// those asked for are taken for its answer; any other is one set by
    /// others and taken over.
    fn saw(&mut self, level: f32, now: u64) {
        if let Some(a) = &mut self.asked
            && a.read.0 != level
        {
            a.read = (level, now);
        }
        if !same(level, self.shown) {
            let ours = self.asked.as_ref().is_some_and(|a| self.on_the_way(a, level));
            self.shown = level;
            match &mut self.asked {
                Some(a) if ours => {
                    if !a.changed {
                        self.late = Some(now - a.first);
                    }
                    a.changed = true;
                    a.at_once = false;
                }
                asked => {
                    self.percent = wheel::percent(level);
                    asked.take_if(|a| !a.others);
                    asked.iter_mut().for_each(|a| a.changed = true);
                }
            }
        }
        self.settle(level, now);
    }

    /// Whether the device can come by `level` with what was asked for: it
    /// goes that way, and not beyond the answer to the furthest. Before
    /// that answer is known, its steps may take it somewhat beyond.
    fn on_the_way(&self, a: &Asked, level: f32) -> bool {
        let answer = |percent: u32, beyond: f32| {
            let guess = percent as f32 / 100.0 + beyond;
            self.answers.get(&percent).copied().unwrap_or(guess)
        };
        if a.others {
            false
        } else if level > self.shown {
            a.up && level <= answer(a.high, COARSEST) + SAME
        } else {
            a.down && level >= answer(a.low, -COARSEST) - SAME
        }
    }

    /// Ends the wait once the known answer shows, or nothing changes any
    /// more.
    fn settle(&mut self, level: f32, now: u64) {
        let Some(a) = &self.asked else {
            return;
        };
        let answer = self.answers.get(&self.percent).copied();
        let answered = answer.is_some_and(|answer| same(answer, self.shown));
        // Going there and back, the device shows a level more than once.
        if answered && a.up != a.down && !a.others {
            self.asked = None;
            return;
        }
        let wait = if a.changed { self.wait() } else { LATEST_MS };
        if now - a.last.max(a.read.1) < wait && now - a.last < RESTLESS_MS {
            return;
        }
        self.shown = level;
        if a.others {
            self.percent = wheel::percent(self.shown);
        } else if answer.is_some() && !answered {
            // Others came in between, now or when the answer was noted.
            self.answers.remove(&self.percent);
            self.percent = wheel::percent(self.shown);
        } else {
            self.answers.insert(self.percent, self.shown);
        }
        self.prompt = a.at_once;
        self.asked = None;
    }

    fn wait(&self) -> u64 {
        self.late.map_or(LATEST_MS, |late| (late + late / 2 + 50).clamp(QUIET_MS, LATEST_MS))
    }

    /// Others are changing the volume or the mute just now. The mute key
    /// leaves alone what was asked for of the volume.
    fn others(&mut self, key: Key) {
        if key == Key::Volume
            && let Some(a) = &mut self.asked
        {
            a.others = true;
            if a.changed {
                self.percent = wheel::percent(self.shown);
            }
        }
        (self.mute, self.still_muted) = (None, false);
    }

    /// Whether an unmuting that shows now can be one asked for here. With
    /// some asked for in quick turn, a late device shows each of them.
    fn unmutes(&self, now: u64) -> bool {
        self.unmuted.is_some_and(|at| now.saturating_sub(at) < self.wait())
    }

    /// The mute, when the device shows `on`.
    fn saw_mute(&mut self, on: bool, now: u64) -> bool {
        self.still_muted &= on;
        match self.mute {
            Some((asked, at)) if asked != on => {
                if now.saturating_sub(at) < self.wait() {
                    return asked;
                }
                self.still_muted = on;
            }
            _ => {}
        }
        self.mute = None;
        on
    }
}

fn same(a: f32, b: f32) -> bool {
    (a - b).abs() < SAME
}

/// The output device's volume. The device is looked up for each use, so a
/// change of output device needs no handling.
pub struct Volume<D> {
    devices: D,
    /// By their UID.
    known: BTreeMap<String, Known>,
    zero_mutes: ZeroMutes<String>,
}

impl<D: Devices> Volume<D> {
    pub fn new(devices: D) -> Self {
        Self { devices, known: BTreeMap::new(), zero_mutes: ZeroMutes::default() }
    }

    /// Moves the volume `notches` steps of `step` percent, up when
    /// positive. The mute follows [`wheel::next_mute`].
    pub fn step(&mut self, notches: i32, step: u32, limits: Limits) -> Option<Level> {
        let (uid, now) = self.level()?;
        let to = wheel::percent(wheel::next_level(now.percent as f32 / 100.0, notches, step));
        self.change(uid, now, to, notches > 0, limits)
    }

    /// Sets the volume to `percent`. The mute follows [`wheel::next_mute`].
    pub fn set(&mut self, percent: u32, limits: Limits) -> Option<Level> {
        let (uid, now) = self.level()?;
        let to = percent.min(100);
        self.change(uid, now, to, to > now.percent, limits)
    }

    /// Mutes, or unmutes when muted. None for a device that cannot.
    pub fn toggle_mute(&mut self) -> Option<Level> {
        let (uid, now) = self.level()?;
        let known = self.known.get_mut(&uid)?;
        if !self.devices.can_mute(known.device) {
            return None;
        }
        ask_mute(&self.devices, known, !now.muted)?;
        known.still_muted = false;
        self.zero_mutes.set(&uid, false);
        Some(Level { muted: !now.muted, ..now })
    }

    /// A key of the keyboard is changing the volume or the mute of the output
    /// device just now. Without being told, that is worked out from the
    /// levels the device shows.
    pub fn others(&mut self, key: Key) {
        let device = self.devices.output();
        if let Some(known) = self.known.values_mut().find(|k| Some(k.device) == device) {
            known.others(key);
        }
        if key == Key::Mute
            && let Some(uid) = device.and_then(|device| self.devices.uid(device))
        {
            self.zero_mutes.set(&uid, false);
        }
    }

    /// Forgets that a mute came from reaching 0 once others took it off: the
    /// next one is theirs.
    fn heed_unmuting(&mut self) {
        let now = self.devices.now();
        for device in self.devices.unmuted() {
            let mut known = self.known.iter().filter(|(_, k)| k.device == device && !k.unmutes(now));
            if let Some((uid, _)) = known.next() {
                self.zero_mutes.set(uid, false);
            }
        }
    }

    /// Looks whether the devices show by now what was asked for. To be
    /// called often while it returns true: that tells a late answer from a
    /// change by others.
    pub fn poll(&mut self) -> bool {
        self.heed_unmuting();
        let now = self.devices.now();
        let mut waiting = false;
        for known in self.known.values_mut() {
            if known.asked.is_some() {
                match self.devices.volume(known.device) {
                    Some(level) => known.saw(level, now),
                    None => known.asked = None,
                }
            }
            if known.mute.is_some() {
                known.saw_mute(self.devices.muted(known.device).unwrap_or(false), now);
            }
            waiting |= known.asked.is_some() || known.mute.is_some();
        }
        waiting
    }

    /// The UID of the device in use and its level. None without one, or for
    /// one without a volume, such as a monitor.
    fn level(&mut self) -> Option<(String, Level)> {
        self.heed_unmuting();
        let device = self.devices.output()?;
        let shown = self.devices.volume(device)?;
        let muted = self.devices.muted(device).unwrap_or(false);
        let now = self.devices.now();
        let uid = self.devices.uid(device).unwrap_or_else(|| device.to_string());
        let known = self.known.entry(uid.clone()).or_insert_with(|| {
            self.devices.watch_mute(device);
            Known::new(device, shown)
        });
        if known.device != device {
            // Back after it was unplugged.
            (known.device, known.asked, known.mute) = (device, None, None);
            self.devices.watch_mute(device);
        }
        known.saw(shown, now);
        let level = Level { percent: known.percent, muted: known.saw_mute(muted, now) };
        if !level.muted && !known.unmutes(now) {
            self.zero_mutes.set(&uid, false);
        }
        Some((uid, level))
    }

    fn change(&mut self, uid: String, now: Level, to: u32, up: bool, limits: Limits) -> Option<Level> {
        let to = wheel::capped(now.percent, to, limits.max);
        let devices = &self.devices;
        let known = self.known.get_mut(&uid)?;
        // An unmuting the device dropped is asked for again.
        let on = now.muted && !std::mem::take(&mut known.still_muted);
        let mute = Mute { on, by_zero: self.zero_mutes.has(&uid) };
        let next = wheel::next_mute(mute, now.percent, to, up, limits.keep_mute);
        let can_mute = devices.can_mute(known.device);
        let mut muted = now.muted;
        // Muting first and unmuting last keeps a muted change silent. A
        // device that cannot be muted has its volume changed all the same.
        if can_mute && next.on && !muted {
            muted = ask_mute(devices, known, true).is_some();
        }
        if to != now.percent && ask_volume(devices, known, to).is_none() {
            if muted && !now.muted {
                ask_mute(devices, known, false);
            }
            return None;
        }
        if can_mute && !next.on && muted {
            muted = ask_mute(devices, known, false).is_none();
        }
        self.zero_mutes.set(&uid, next.by_zero && muted);
        Some(Level { percent: to, muted })
    }
}

fn ask_volume(devices: &impl Devices, known: &mut Known, percent: u32) -> Option<()> {
    devices.set_volume(known.device, percent as f32 / 100.0)?;
    known.ask(percent, devices.volume(known.device)?, devices.now());
    Some(())
}

fn ask_mute(devices: &impl Devices, known: &mut Known, on: bool) -> Option<()> {
    devices.set_muted(known.device, on)?;
    let now = devices.now();
    known.mute = Some((on, now));
    if !on {
        known.unmuted = Some(now);
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use super::*;

    const FREE: Limits = Limits { keep_mute: true, max: 100 };
    /// Long enough for every device.
    const SETTLED: u64 = 4000;

    /// How a device keeps a level in steps.
    #[derive(Clone, Copy, Debug)]
    enum Steps {
        Nearest(u32),
        Down(u32),
        Square(u32),
        Root(u32),
    }

    impl Steps {
        const ALL: [Self; 12] = [
            Self::Nearest(16),
            Self::Nearest(32),
            Self::Nearest(50),
            Self::Nearest(127),
            Self::Down(16),
            Self::Down(32),
            Self::Down(64),
            Self::Down(100),
            Self::Square(50),
            Self::Square(127),
            Self::Root(64),
            Self::Root(127),
        ];

        fn keep(self, level: f32) -> f32 {
            let nearest = |level: f32, n: u32| (level * n as f32).round() / n as f32;
            match self {
                Self::Nearest(n) => nearest(level, n),
                Self::Down(n) => (level * n as f32).floor() / n as f32,
                Self::Square(n) => nearest(level.sqrt(), n).powi(2),
                Self::Root(n) => nearest(level.powi(2), n).sqrt(),
            }
        }
    }

    /// How a device shows a change, in milliseconds.
    #[derive(Clone, Copy, Debug)]
    enum Answer {
        /// All at once, this long after.
        After(u64),
        /// Moving there for this long, from the start on.
        Moving(u64),
    }

    impl Answer {
        const ALL: [Self; 9] = [
            Self::After(0),
            Self::After(20),
            Self::After(100),
            Self::Moving(60),
            Self::Moving(200),
            Self::After(500),
            Self::After(1000),
            Self::Moving(600),
            Self::Moving(1500),
        ];

        fn delay(self) -> u64 {
            match self {
                Self::After(ms) => ms,
                Self::Moving(_) => 0,
            }
        }
    }

    struct Device {
        steps: Steps,
        answer: Answer,
        volume: f32,
        /// Where a moving volume started, when, and where it goes.
        moving: Option<(f32, u64, f32)>,
        muted: Option<bool>,
        can_mute: bool,
        /// Unmutings it says were done, and does not do.
        drops: u32,
        fails: bool,
        volumes: Vec<(u64, f32)>,
        mutes: Vec<(u64, bool)>,
        watched: bool,
        /// Whether the mute was taken off since that was last asked.
        unmuted: bool,
    }

    #[derive(Clone)]
    struct Fake {
        time: Rc<Cell<u64>>,
        used: Rc<Cell<u32>>,
        uids: Rc<RefCell<Vec<&'static str>>>,
        devices: Rc<RefCell<Vec<Device>>>,
    }

    impl Fake {
        fn new(devices: &[(Steps, Answer)], start: f32) -> (Self, Volume<Self>) {
            let device = |&(steps, answer): &(Steps, Answer)| Device {
                steps,
                answer,
                volume: steps.keep(start),
                moving: None,
                muted: Some(false),
                can_mute: true,
                drops: 0,
                fails: false,
                volumes: Vec::new(),
                mutes: Vec::new(),
                watched: false,
                unmuted: false,
            };
            let fake = Self {
                time: Rc::new(Cell::new(1000)),
                used: Rc::default(),
                uids: Rc::new(RefCell::new(vec!["a", "b"])),
                devices: Rc::new(RefCell::new(devices.iter().map(device).collect())),
            };
            (fake.clone(), Volume::new(fake))
        }

        fn one(steps: Steps, answer: Answer, start: f32) -> (Self, Volume<Self>) {
            Self::new(&[(steps, answer)], start)
        }

        fn with<R>(&self, device: u32, f: impl FnOnce(&mut Device) -> R) -> R {
            let d = &mut self.devices.borrow_mut()[device as usize];
            let now = self.time.get();
            while d.volumes.first().is_some_and(|(at, _)| *at <= now) {
                d.volume = d.volumes.remove(0).1;
            }
            while d.mutes.first().is_some_and(|(at, _)| *at <= now) {
                let on = d.mutes.remove(0).1;
                d.unmuted |= d.watched && !on && d.muted == Some(true);
                d.muted = Some(on);
            }
            if let (Some((from, start, to)), Answer::Moving(ms)) = (d.moving, d.answer) {
                let part = ((now - start + 1) as f32 / ms as f32).min(1.0);
                d.volume = if part < 1.0 { from + (to - from) * part } else { to };
            }
            f(d)
        }

        /// Another program sets the volume.
        fn other(&self, level: f32) {
            self.set_volume(self.used.get(), level);
        }

        fn shown(&self) -> f32 {
            self.volume(self.used.get()).unwrap()
        }
    }

    impl Devices for Fake {
        fn uid(&self, device: u32) -> Option<String> {
            Some(self.uids.borrow()[device as usize].to_string())
        }
        fn output(&self) -> Option<u32> {
            Some(self.used.get())
        }
        fn volume(&self, device: u32) -> Option<f32> {
            Some(self.with(device, |d| d.volume))
        }
        fn set_volume(&self, device: u32, level: f32) -> Option<()> {
            let now = self.time.get();
            self.with(device, |d| {
                let to = d.steps.keep(level);
                match d.answer {
                    _ if d.fails => return None,
                    Answer::After(ms) => d.volumes.push((now + ms, to)),
                    Answer::Moving(_) => d.moving = Some((d.volume, now, to)),
                }
                Some(())
            })
        }
        fn muted(&self, device: u32) -> Option<bool> {
            self.with(device, |d| d.muted)
        }
        fn set_muted(&self, device: u32, on: bool) -> Option<()> {
            let now = self.time.get();
            self.with(device, |d| {
                if !on && d.drops > 0 {
                    d.drops -= 1;
                } else if d.can_mute {
                    d.mutes.push((now + d.answer.delay(), on));
                }
                d.can_mute.then_some(())
            })
        }
        fn can_mute(&self, device: u32) -> bool {
            self.with(device, |d| d.can_mute)
        }
        fn watch_mute(&self, device: u32) {
            self.with(device, |d| d.watched = true);
        }
        fn unmuted(&self) -> Vec<u32> {
            let count = self.devices.borrow().len() as u32;
            (0..count).filter(|&i| self.with(i, |d| std::mem::take(&mut d.unmuted))).collect()
        }
        fn now(&self) -> u64 {
            self.time.get()
        }
    }

    /// Lets time pass, polling every 10 ms while asked to, as the program
    /// does.
    fn pass(fake: &Fake, volume: &mut Volume<Fake>, ms: u64) {
        let (mut now, end) = (fake.time.get(), fake.time.get() + ms);
        while now < end {
            now = (now / 10 * 10 + 10).min(end);
            fake.time.set(now);
            if now % 10 == 0 && !volume.poll() {
                break;
            }
        }
        fake.time.set(end);
    }

    /// Every kind of device.
    fn kinds() -> impl Iterator<Item = (Steps, Answer)> {
        Steps::ALL.into_iter().flat_map(|s| Answer::ALL.map(|a| (s, a)))
    }

    #[test]
    fn notches_add_up_on_every_device() {
        for (steps, answer) in kinds() {
            for (start, step) in [0.2, 0.5, 0.8].into_iter().flat_map(|s| [1, 2, 5].map(|p| (s, p))) {
                for gap in [0, 1, 5, 10, 30, 90, 150, 290, 310, 500] {
                    for notches in [1, -1] {
                        let (f, mut v) = Fake::one(steps, answer, start);
                        let mut percent = wheel::percent(f.shown()) as i32;
                        let case = format!("{steps:?} {answer:?} {start} {step}% every {gap} ms");
                        // There, and half of the way back.
                        for turn in [notches; 12].into_iter().chain([-notches; 6]) {
                            percent = (percent + turn * step).clamp(0, 100);
                            let level = v.step(turn, step as u32, FREE).unwrap();
                            assert_eq!(level.percent as i32, percent, "{case}");
                            pass(&f, &mut v, gap);
                        }
                        pass(&f, &mut v, SETTLED);
                        assert_eq!(f.shown(), steps.keep(percent as f32 / 100.0), "{case}");
                    }
                }
            }
        }
    }

    /// What is known when others change the volume.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Told {
        /// The device's answer to the notch before it.
        Answer,
        /// That a volume key was pressed.
        Key,
        Nothing,
    }

    #[test]
    fn changes_by_others_are_taken_over() {
        let kinds = kinds().flat_map(|k| [1, -1].map(|n| (k, n)));
        for (((steps, answer), notch), told) in
            kinds.flat_map(|k| [Told::Answer, Told::Key, Told::Nothing].map(|t| (k, t)))
        {
            for (after, to) in [0, 5, 50, 400].into_iter().flat_map(|a| (5..=95).map(move |t| (a, t))) {
                let (f, mut v) = Fake::one(steps, answer, 0.5);
                let asked = 50 + notch * 2;
                // Far enough to show how the device answers.
                let first = if told == Told::Answer { asked } else { 80 };
                for percent in [80, first, 50] {
                    v.set(percent as u32, FREE).unwrap();
                    pass(&f, &mut v, SETTLED);
                }
                v.step(notch, 2, FREE).unwrap();
                pass(&f, &mut v, after);
                f.other(to as f32 / 100.0);
                if told == Told::Key {
                    v.others(Key::Volume);
                }
                pass(&f, &mut v, SETTLED);
                let kept = f.shown();
                let asked_level = asked as f32 / 100.0;
                if same(kept, steps.keep(asked_level)) {
                    continue;
                }
                let got = v.step(notch, 2, FREE).unwrap().percent as i32;
                let right = got == (wheel::percent(kept) as i32 + notch * 2).clamp(0, 100);
                // Beyond the notch the way it went, or back before it.
                let went = (kept - steps.keep(0.5)) * notch as f32;
                let beyond = (kept - asked_level) * notch as f32;
                let unclear = told == Told::Nothing
                    && !matches!(answer, Answer::After(0))
                    && went > -SAME
                    && beyond < COARSEST + SAME;
                assert!(
                    right || (unclear && got == asked + notch * 2),
                    "{steps:?} {answer:?} {told:?} {to}% {after} ms after {asked}%: {got}, was {kept}"
                );
            }
        }
    }

    #[test]
    fn back_and_forth_over_known_answers() {
        for (steps, answer) in kinds() {
            for gap in [0, 10, 30, 60, 90, 150, 400] {
                let (f, mut v) = Fake::one(steps, answer, 0.8);
                for percent in [54, 52, 50, 48, 50] {
                    v.set(percent, FREE).unwrap();
                    pass(&f, &mut v, SETTLED);
                }
                let mut percent = 50;
                for notch in [1, 1, -1, 1, -1, -1, -1, 1, 1, 1, -1, 1] {
                    percent += notch * 2;
                    let level = v.step(notch, 2, FREE).unwrap();
                    assert_eq!(level.percent as i32, percent, "{steps:?} {answer:?} {gap} ms");
                    pass(&f, &mut v, gap);
                }
            }
        }
    }

    #[test]
    fn beyond_a_known_answer_is_by_others() {
        let (f, mut v) = Fake::one(Steps::Nearest(100), Answer::After(100), 0.5);
        for percent in [52, 50] {
            v.set(percent, FREE).unwrap();
            pass(&f, &mut v, SETTLED);
        }
        // Both show between two looks at the device.
        pass(&f, &mut v, 3);
        v.step(1, 2, FREE).unwrap();
        pass(&f, &mut v, 5);
        f.other(0.58);
        pass(&f, &mut v, 120);
        assert_eq!(v.step(1, 2, FREE).unwrap().percent, 60);
    }

    #[test]
    fn an_answer_noted_wrong_is_noted_anew() {
        let (f, mut v) = Fake::one(Steps::Nearest(32), Answer::After(20), 0.5);
        v.set(52, FREE).unwrap();
        pass(&f, &mut v, 50);
        f.other(0.59);
        pass(&f, &mut v, SETTLED);
        for percent in [50, 52, 50, 52] {
            v.set(percent, FREE).unwrap();
            pass(&f, &mut v, SETTLED);
        }
        assert_eq!(v.step(1, 1, FREE).unwrap().percent, 53);
    }

    #[test]
    fn a_late_device_is_waited_for_after_a_quick_change_by_others() {
        let (f, mut v) = Fake::one(Steps::Nearest(32), Answer::After(1000), 0.5);
        v.step(1, 2, FREE).unwrap();
        // As with a knob on the device.
        f.with(0, |d| d.volume = 0.59375);
        pass(&f, &mut v, SETTLED);
        v.set(54, FREE).unwrap();
        pass(&f, &mut v, SETTLED);
        v.set(57, FREE).unwrap();
        pass(&f, &mut v, SETTLED);
        assert_eq!(v.step(1, 1, FREE).unwrap().percent, 58);
    }

    #[test]
    fn a_restless_device_is_not_looked_at_for_ever() {
        let (f, mut v) = Fake::one(Steps::Nearest(100), Answer::After(20), 0.5);
        v.step(1, 2, FREE).unwrap();
        let polls = (0..1000).take_while(|i| {
            f.time.set(f.time.get() + 10);
            f.with(0, |d| d.volume = 0.52 + (i % 2) as f32 * 0.0001);
            v.poll()
        });
        assert_eq!(polls.count(), 499);
        assert_eq!(v.step(1, 2, FREE).unwrap().percent, 54);
    }

    #[test]
    fn a_quick_device_is_waited_for_shortly() {
        let (f, mut v) = Fake::one(Steps::Nearest(100), Answer::After(20), 0.5);
        v.step(1, 2, FREE).unwrap();
        pass(&f, &mut v, 400);
        f.other(0.55);
        pass(&f, &mut v, 100);
        assert_eq!(v.step(1, 2, FREE).unwrap().percent, 57);
    }

    #[test]
    fn a_notch_after_a_volume_key_counts_as_ever() {
        let (f, mut v) = Fake::one(Steps::Nearest(32), Answer::After(100), 0.5);
        v.step(1, 2, FREE).unwrap();
        pass(&f, &mut v, 10);
        f.other(0.59);
        v.others(Key::Volume);
        pass(&f, &mut v, 150);
        assert_eq!(v.step(1, 1, FREE).unwrap().percent, 60);
        pass(&f, &mut v, SETTLED);
        assert_eq!(v.step(1, 1, FREE).unwrap().percent, 61);
    }

    #[test]
    fn the_mute_key_leaves_the_notches() {
        for (steps, answer) in kinds() {
            for (gap, after) in [0, 5, 30, 90, 150].into_iter().flat_map(|g| (0..=10).map(move |a| (g, a))) {
                let (f, mut v) = Fake::one(steps, answer, 0.3);
                let start = wheel::percent(f.shown());
                for i in 0..=10 {
                    if i == after {
                        f.set_muted(0, true);
                        v.others(Key::Mute);
                    }
                    let level = v.step(1, 2, FREE).unwrap();
                    let case = format!("{steps:?} {answer:?} {gap} ms, mute before {after}");
                    assert_eq!(level.percent, start + (i + 1) * 2, "{case}");
                    pass(&f, &mut v, gap);
                }
                pass(&f, &mut v, SETTLED);
                assert_eq!(f.shown(), steps.keep((start + 22) as f32 / 100.0));
                assert_eq!(f.muted(0), Some(true));
            }
        }
    }

    #[test]
    fn a_device_is_known_as_prompt_after_the_first_notches() {
        // The steps of 1/32 do not show every notch.
        for steps in [Steps::Nearest(100), Steps::Nearest(32)] {
            for notches in [1, 2, 5] {
                let (f, mut v) = Fake::one(steps, Answer::After(0), 0.5);
                for _ in 0..notches {
                    v.step(1, 2, FREE).unwrap();
                    pass(&f, &mut v, 20);
                }
                pass(&f, &mut v, QUIET_MS);
                let percent = v.step(1, 2, FREE).unwrap().percent;
                // Without being told of the key.
                f.other(percent as f32 / 100.0 + 0.0625);
                pass(&f, &mut v, 40);
                let start = wheel::percent(f.shown());
                for i in 1..=5 {
                    let level = v.step(1, 2, FREE).unwrap();
                    assert_eq!(level.percent, start + i * 2, "{steps:?} {notches}");
                }
            }
        }
    }

    #[test]
    fn a_percent_by_others_is_seen() {
        for (from, to) in (1..99).flat_map(|p| [(p, p - 1), (p, p + 1)]) {
            let (f, mut v) = Fake::one(Steps::Nearest(100), Answer::After(0), 1.0);
            v.set(from, FREE).unwrap();
            pass(&f, &mut v, SETTLED);
            f.other(to as f32 / 100.0);
            assert_eq!(v.step(1, 1, FREE).unwrap().percent, to + 1);
            f.other(to as f32 / 100.0);
            assert_eq!(v.step(1, 1, FREE).unwrap().percent, to + 1);
        }
    }

    #[test]
    fn every_device_keeps_its_mute_of_zero() {
        for answer in Answer::ALL {
            let (f, mut v) = Fake::new(&[(Steps::Nearest(100), answer); 2], 0.5);
            for device in [0, 1] {
                f.used.set(device);
                assert_eq!(v.set(0, FREE), Some(Level { percent: 0, muted: true }));
                pass(&f, &mut v, SETTLED);
            }
            for device in [1, 0] {
                f.used.set(device);
                // The second notch comes before a late device unmutes.
                for percent in [2, 4] {
                    assert_eq!(v.step(1, 2, FREE), Some(Level { percent, muted: false }));
                }
                pass(&f, &mut v, SETTLED);
                assert_eq!(f.muted(device), Some(false));
            }
        }
    }

    #[test]
    fn a_device_plugged_in_again_is_known() {
        for answer in Answer::ALL {
            let (f, mut v) = Fake::new(&[(Steps::Nearest(100), answer); 2], 0.5);
            v.set(0, FREE).unwrap();
            pass(&f, &mut v, SETTLED);
            // The same device under another id, as it was left.
            *f.uids.borrow_mut() = vec!["b", "a"];
            f.used.set(1);
            f.with(1, |d| (d.volume, d.muted) = (0.0, Some(true)));
            assert_eq!(v.step(1, 2, FREE), Some(Level { percent: 2, muted: false }));
            pass(&f, &mut v, SETTLED);
            assert_eq!((f.shown(), f.muted(1)), (0.02, Some(false)));
        }
    }

    #[test]
    fn the_users_mute_is_kept() {
        for answer in Answer::ALL {
            let (f, mut v) = Fake::one(Steps::Nearest(100), answer, 0.5);
            assert_eq!(v.toggle_mute(), Some(Level { percent: 50, muted: true }));
            assert_eq!(v.step(1, 2, FREE), Some(Level { percent: 52, muted: true }));
            pass(&f, &mut v, SETTLED);
            let limits = Limits { keep_mute: false, max: 100 };
            assert_eq!(v.step(1, 2, limits), Some(Level { percent: 54, muted: false }));
            pass(&f, &mut v, SETTLED);
            // Muted elsewhere.
            f.set_muted(0, true);
            pass(&f, &mut v, SETTLED);
            assert_eq!(v.step(1, 2, FREE), Some(Level { percent: 56, muted: true }));
        }
    }

    #[test]
    fn a_dropped_unmuting_is_asked_for_again() {
        let (f, mut v) = Fake::one(Steps::Nearest(100), Answer::After(0), 0.5);
        v.set(0, FREE).unwrap();
        f.with(0, |d| d.drops = 1);
        for (percent, muted) in [(2, true), (4, false)] {
            assert_eq!(v.step(1, 2, FREE), Some(Level { percent, muted: false }));
            pass(&f, &mut v, SETTLED);
            assert_eq!(f.muted(0), Some(muted));
        }
        f.set_muted(0, true);
        assert_eq!(v.step(1, 2, FREE), Some(Level { percent: 6, muted: true }));
    }

    #[test]
    fn a_failed_change_leaves_no_mute() {
        let (f, mut v) = Fake::one(Steps::Nearest(100), Answer::After(0), 0.02);
        f.with(0, |d| d.fails = true);
        assert_eq!(v.step(-1, 2, FREE), None);
        assert_eq!((f.shown(), f.muted(0)), (0.02, Some(false)));
        f.with(0, |d| d.fails = false);
        assert_eq!(v.step(-1, 2, FREE), Some(Level { percent: 0, muted: true }));
        assert_eq!(v.step(1, 2, FREE), Some(Level { percent: 2, muted: false }));
    }

    /// Reaches 0, then has someone take the mute off and put it on again,
    /// with the mute key on a device that tells nothing, or else unseen.
    fn muted_again(answer: Answer, key: bool) -> (Fake, Volume<Fake>) {
        let (f, mut v) = Fake::one(Steps::Nearest(100), answer, 0.02);
        assert_eq!(v.step(-1, 2, FREE), Some(Level { percent: 0, muted: true }));
        pass(&f, &mut v, SETTLED);
        for on in [false, true] {
            f.set_muted(0, on);
            if key {
                f.with(0, |d| d.watched = false);
                v.others(Key::Mute);
            }
            pass(&f, &mut v, SETTLED);
            assert_eq!(f.muted(0), Some(on));
        }
        (f, v)
    }

    #[test]
    fn a_mute_of_zero_taken_off_and_put_on_again_is_the_users() {
        for (answer, key) in Answer::ALL.into_iter().flat_map(|a| [(a, true), (a, false)]) {
            let (f, mut v) = muted_again(answer, key);
            assert_eq!(v.step(1, 2, FREE), Some(Level { percent: 2, muted: true }), "{answer:?}");
            pass(&f, &mut v, SETTLED);
            assert_eq!(f.muted(0), Some(true), "{answer:?}");
            let limits = Limits { keep_mute: false, ..FREE };
            assert_eq!(v.step(1, 2, limits), Some(Level { percent: 4, muted: false }));
        }
    }

    #[test]
    fn the_users_mute_of_a_device_put_aside_is_seen() {
        let (f, mut v) = Fake::new(&[(Steps::Nearest(100), Answer::After(0)); 2], 0.5);
        v.set(0, FREE).unwrap();
        pass(&f, &mut v, SETTLED);
        f.used.set(1);
        v.step(1, 2, FREE).unwrap();
        for on in [false, true] {
            f.set_muted(0, on);
            pass(&f, &mut v, SETTLED);
        }
        f.used.set(0);
        assert_eq!(v.step(1, 2, FREE), Some(Level { percent: 2, muted: true }));
    }

    #[test]
    fn unmuting_here_is_not_taken_for_the_users() {
        for (answer, gap) in Answer::ALL.into_iter().flat_map(|a| [0, 10, 90, 400].map(|g| (a, g))) {
            let (f, mut v) = Fake::one(Steps::Nearest(100), answer, 0.02);
            for notch in [-1, 1, -1, 1, -1] {
                v.step(notch, 2, FREE).unwrap();
                pass(&f, &mut v, gap);
            }
            pass(&f, &mut v, SETTLED);
            assert_eq!(f.muted(0), Some(true));
            assert_eq!(v.step(1, 2, FREE), Some(Level { percent: 2, muted: false }), "{answer:?} {gap}");
        }
    }

    #[test]
    fn without_a_mute_only_the_volume_changes() {
        for muted in [None, Some(false)] {
            let (f, mut v) = Fake::one(Steps::Nearest(100), Answer::After(0), 0.02);
            f.with(0, |d| (d.muted, d.can_mute) = (muted, false));
            assert_eq!(v.step(-1, 2, FREE), Some(Level { percent: 0, muted: false }));
            assert_eq!(f.shown(), 0.0);
            assert_eq!(v.toggle_mute(), None);
            assert_eq!(v.step(1, 2, FREE), Some(Level { percent: 2, muted: false }));
        }
    }

    #[test]
    fn stops_at_the_maximum() {
        let (_, mut v) = Fake::one(Steps::Nearest(32), Answer::After(0), 0.5);
        let limits = Limits { keep_mute: true, max: 53 };
        let percents = [1, 1, 1, -1].map(|n| v.step(n, 2, limits).unwrap().percent);
        assert_eq!(percents, [52, 53, 53, 51]);
    }
}
