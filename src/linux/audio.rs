//! The volume, the output devices and the microphone's mute through the
//! PulseAudio protocol, which PipeWire speaks too.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use libpulse_binding::callbacks::ListResult;
use libpulse_binding::context::subscribe::InterestMaskSet;
use libpulse_binding::context::{Context, FlagSet, State};
use libpulse_binding::mainloop::api::Mainloop as MainloopApi;
use libpulse_binding::mainloop::events::timer::TimeEvent;
use libpulse_binding::mainloop::threaded::Mainloop;
use libpulse_binding::operation::{self, Operation};
use libpulse_binding::time::MonotonicTs;
use libpulse_binding::volume::{ChannelVolumes, Volume};

use super::{Event, logic};
use crate::config::Settings;
use crate::outputs::{Output, Outputs};
use crate::wheel::{self, Mute, ZeroMutes};

/// How long the program waits for a server to be reached, and for each
/// answer of it: nothing else is done meanwhile.
const REACHED: Duration = Duration::from_secs(1);
const ANSWERED: Duration = Duration::from_millis(500);
/// How long a server that did not do so is left alone.
const PAUSE: Duration = Duration::from_secs(1);

/// The volume in whole percent, above 100 when set so elsewhere, and the
/// mute.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Level {
    pub percent: u32,
    pub muted: bool,
}

pub struct Audio {
    events: Sender<Event>,
    server: Option<Server>,
    /// When no server could be reached.
    failed: Option<Instant>,
    /// The devices muted by reaching 0.
    muted_by_zero: ZeroMutes<String>,
    /// The channels of each device when last above 0, where they have no
    /// balance.
    balance: HashMap<String, ChannelVolumes>,
    late: Late,
    panel: Panel,
}

/// An output device or microphone as the server has it.
struct Device {
    name: String,
    description: String,
    volumes: ChannelVolumes,
    muted: bool,
    /// Whether it records what an output plays.
    monitor: bool,
}

impl Device {
    fn level(&self) -> Level {
        Level { percent: percent(self.volumes.max()), muted: self.muted }
    }
}

fn percent(volume: Volume) -> u32 {
    let normal = u64::from(Volume::NORMAL.0);
    ((u64::from(volume.0) * 100 + normal / 2) / normal) as u32
}

fn volume(percent: u32) -> Volume {
    Volume(((u64::from(percent) * u64::from(Volume::NORMAL.0) + 50) / 100) as u32)
}

/// `now` with the loudest channel at `to`, and the others as they are to
/// it. When all are at 0, as they were to it in `kept`.
fn balanced(now: &ChannelVolumes, kept: Option<&ChannelVolumes>, to: Volume) -> Option<ChannelVolumes> {
    let kept = kept.filter(|kept| now.max() == Volume::MUTED && kept.len() == now.len());
    let mut volumes = *kept.unwrap_or(now);
    volumes.scale(to)?;
    Some(volumes)
}

impl Audio {
    /// The main thread gets [`Event::Audio`] when something changes.
    pub fn new(events: Sender<Event>) -> Self {
        let mut audio = Self {
            events,
            server: None,
            failed: None,
            muted_by_zero: ZeroMutes::default(),
            balance: HashMap::new(),
            late: Late::default(),
            panel: Panel::default(),
        };
        audio.connect();
        audio
    }

    /// Whether there is a server that answers, after trying to reach one.
    pub fn connect(&mut self) -> bool {
        if self.server.as_ref().is_none_or(|s| !s.is_good()) {
            // The old connection is ended before the new one is made.
            self.server = None;
            if self.failed.is_some_and(|at| at.elapsed() < PAUSE) {
                return false;
            }
            self.server = Server::connect(self.events.clone());
            self.failed = self.server.is_none().then(Instant::now);
        }
        self.server.as_ref().is_some_and(|s| !s.is_stuck())
    }

    fn server(&mut self) -> Option<&mut Server> {
        if self.connect() { self.server.as_mut() } else { None }
    }

    /// The default output device. Looked up each time, so a change of
    /// output device needs no handling.
    fn output(&mut self) -> Option<(Device, Level)> {
        let server = self.server()?;
        let name = server.defaults()?.0?;
        let device = server.sink(&name)?;
        let level = self.late.read(&name, device.level(), Instant::now());
        if !level.muted {
            self.muted_by_zero.set(&name, false);
        }
        if level.percent > 0 && device.volumes.max() > Volume::MUTED {
            self.balance.insert(name, device.volumes);
        }
        Some((device, level))
    }

    /// Moves the volume `notches` of the settings' steps, up when positive.
    /// The mute follows [`wheel::next_mute`], and the maximum
    /// [`wheel::capped`].
    pub fn step(&mut self, notches: i32, settings: &Settings) -> Option<Level> {
        let (device, now) = self.output()?;
        let to = logic::stepped(now.percent, notches, settings.step);
        self.change(device, now, now, to, notches > 0, settings)
    }

    /// As [`Audio::step`], for a turn of the wheel. `on_panel` is whether
    /// the panel may have changed the volume by the same turn, see [`Panel`].
    pub fn wheel(&mut self, notches: i32, on_panel: bool, settings: &Settings) -> Option<Level> {
        if !on_panel {
            return self.step(notches, settings);
        }
        let (device, told) = self.output()?;
        let name = device.name.clone();
        let now = self.panel.before(&name, told, Instant::now());
        let to = logic::stepped(now.percent, notches, settings.step);
        let level = self.change(device, told, now, to, notches > 0, settings)?;
        self.panel.turned(&name, level, Instant::now());
        Some(level)
    }

    /// Sets the volume to `percent`. The mute and the maximum are as for
    /// [`Audio::step`].
    pub fn set(&mut self, percent: u32, settings: &Settings) -> Option<Level> {
        let (device, now) = self.output()?;
        let to = percent.min(100);
        self.change(device, now, now, to, to > now.percent, settings)
    }

    /// Mutes, or unmutes when muted.
    pub fn toggle_mute(&mut self) -> Option<Level> {
        let (device, now) = self.output()?;
        self.muted_by_zero.set(&device.name, false);
        self.put(&device, now, Level { muted: !now.muted, ..now })
    }

    /// Changes a device the server tells to be `told` from `now` to `to`.
    fn change(
        &mut self,
        device: Device,
        told: Level,
        now: Level,
        to: u32,
        up: bool,
        settings: &Settings,
    ) -> Option<Level> {
        let to = wheel::capped(now.percent, to, settings.max_volume);
        let mute = Mute { on: now.muted, by_zero: self.muted_by_zero.has(&device.name) };
        let next = wheel::next_mute(mute, now.percent, to, up, settings.keep_mute);
        let level = self.put(&device, told, Level { percent: to, muted: next.on })?;
        self.muted_by_zero.set(&device.name, next.by_zero);
        Some(level)
    }

    /// Sets what differs from `now`.
    fn put(&mut self, device: &Device, now: Level, to: Level) -> Option<Level> {
        let server = self.server.as_mut()?;
        // Muting first and unmuting last keeps a muted change silent.
        if to.muted && !now.muted {
            server.mute_sink(&device.name, true)?;
        }
        if to.percent != now.percent {
            let kept = self.balance.get(&device.name);
            let volumes = balanced(&device.volumes, kept, volume(to.percent))?;
            server.set_sink_volumes(&device.name, &volumes)?;
        }
        if !to.muted && now.muted {
            server.mute_sink(&device.name, false)?;
        }
        self.late.wrote(&device.name, now, to, Instant::now());
        self.panel.wrote(&device.name, to);
        Some(to)
    }

    /// Something changed. A mute someone took off is not of reaching 0 any
    /// more when it comes back.
    pub fn heard(&mut self) {
        self.undo_panel();
        for name in self.muted_by_zero.ids().to_vec() {
            let Some(device) = self.server().and_then(|s| s.sink(&name)) else {
                continue;
            };
            if !self.late.read(&name, device.level(), Instant::now()).muted {
                self.muted_by_zero.set(&name, false);
            }
        }
    }

    /// Takes back what the panel made of a turn of the wheel that this
    /// program has used.
    fn undo_panel(&mut self) {
        // Not output(), which takes note of a mute that is about to go.
        let device = self.server().and_then(|s| {
            let name = s.defaults()?.0?;
            s.sink(&name)
        });
        let Some(device) = device else {
            return;
        };
        let now = Instant::now();
        let told = self.late.read(&device.name, device.level(), now);
        if let Some(to) = self.panel.heard(&device.name, told, now) {
            self.put(&device, told, to);
        }
    }

    /// The output devices by the names the desktop shows.
    pub fn outputs(&mut self) -> Outputs {
        let list = self.server().and_then(|server| {
            let current = server.defaults()?.0;
            let list = server.sinks()?.into_iter();
            Some(Outputs { list: list.map(|d| Output { id: d.name, name: d.description }).collect(), current })
        });
        list.unwrap_or_default()
    }

    /// Makes an output device the default one. True when it then is.
    pub fn use_output(&mut self, id: &str) -> bool {
        self.server().and_then(|s| s.set_default_sink(id)).is_some()
    }

    /// Mutes the default microphone, or unmutes it when muted.
    pub fn toggle_microphone(&mut self) -> Option<Level> {
        let server = self.server()?;
        let name = server.defaults()?.1?;
        // Without a microphone the server records from an output.
        let device = server.source(&name).filter(|d| !d.monitor)?;
        server.mute_source(&name, !device.muted)?;
        Some(Level { muted: !device.muted, ..device.level() })
    }
}

/// The server may still tell the old volume right after a change. Takes such
/// an answer for the change.
#[derive(Default)]
struct Late {
    device: String,
    /// What the device was before each of the last changes, and since when
    /// it is not.
    before: Vec<(Level, Instant)>,
    now: Option<Level>,
}

impl Late {
    const FOR: Duration = Duration::from_millis(300);

    fn wrote(&mut self, device: &str, before: Level, to: Level, at: Instant) {
        if self.device != device {
            *self = Self { device: device.to_string(), ..Self::default() };
        }
        if before != to {
            // It is this one again: not an old one any more.
            self.before.retain(|(level, _)| *level != to);
            self.before.push((before, at));
        }
        self.now = Some(to);
    }

    /// The level of a device that the server tells to be `told`.
    fn read(&mut self, device: &str, told: Level, at: Instant) -> Level {
        self.before.retain(|(_, since)| at.duration_since(*since) < Self::FOR);
        match self.now {
            Some(now) if self.device == device && self.before.iter().any(|(level, _)| *level == told) => now,
            _ => told,
        }
    }
}

/// Tells the changes a panel makes by the wheel from those of others. The
/// grab keeps the wheel's buttons from the panel, but a mouse is told twice:
/// Plasma goes by the scroll values, which no grab holds back, and its volume
/// icon changes the volume by the same turn.
#[derive(Default)]
struct Panel {
    device: String,
    /// The last level known of the device.
    known: Option<Level>,
    /// The one before a change by others, and when that was heard of.
    older: Option<(Level, Instant)>,
    /// Until when a change by others is taken for the panel's.
    until: Option<Instant>,
}

impl Panel {
    /// How long before the turn is handled here the panel may have used it,
    /// and how long after.
    const BEFORE: Duration = Duration::from_millis(150);
    const AFTER: Duration = Duration::from_millis(300);

    fn is_after_turn(&self, at: Instant) -> bool {
        self.until.is_some_and(|until| at < until)
    }

    /// The level a turn of the wheel starts from where the server tells
    /// `told`.
    fn before(&self, device: &str, told: Level, at: Instant) -> Level {
        let Some(known) = self.known.filter(|_| self.device == device) else {
            return told;
        };
        // A change not heard of yet is a moment old.
        if told != known {
            return known;
        }
        let older = self.older.filter(|(_, since)| at.duration_since(*since) < Self::BEFORE);
        older.map_or(told, |(level, _)| level)
    }

    fn wrote(&mut self, device: &str, to: Level) {
        if self.device != device {
            *self = Self { device: device.to_string(), ..Self::default() };
        }
        (self.known, self.older) = (Some(to), None);
    }

    fn turned(&mut self, device: &str, to: Level, at: Instant) {
        self.wrote(device, to);
        self.until = Some(at + Self::AFTER);
    }

    /// Takes in the level of the default device. What to set it to again,
    /// if the panel changed it.
    fn heard(&mut self, device: &str, told: Level, at: Instant) -> Option<Level> {
        let known = self.known.filter(|_| self.device == device);
        if known == Some(told) {
            return None;
        }
        if known.is_some() && self.is_after_turn(at) {
            return known;
        }
        self.wrote(device, told);
        self.older = known.map(|level| (level, at));
        None
    }
}

/// A connection to the sound server, whose answers come on a thread of the
/// library. Everything of it is touched with the lock of that thread held.
struct Server {
    mainloop: Rc<RefCell<Mainloop>>,
    context: Option<Context>,
    /// When it last did not answer in time.
    stuck: Option<Instant>,
}

/// Ends a wait for the server, made and dropped with the lock held.
struct Limit {
    over: Rc<Cell<bool>>,
    _timer: Option<TimeEvent<<Mainloop as MainloopApi>::MI>>,
}

impl Limit {
    /// Wakes the waiting thread after `limit`.
    fn new(mainloop: &Rc<RefCell<Mainloop>>, limit: Duration) -> Self {
        let over = Rc::new(Cell::new(false));
        let end: Box<dyn FnMut(_)> = Box::new({
            let (over, signal) = (over.clone(), signal(mainloop));
            move |_| {
                over.set(true);
                signal();
            }
        });
        let _timer = mainloop.borrow_mut().new_timer_event_rt(MonotonicTs::now() + limit, end);
        Self { over, _timer }
    }

    fn is_over(&self) -> bool {
        self.over.get()
    }
}

impl Server {
    fn connect(events: Sender<Event>) -> Option<Self> {
        let mainloop = Rc::new(RefCell::new(Mainloop::new()?));
        let mut context = Context::new(&*mainloop.borrow(), "volumemouse-rs")?;
        context.set_state_callback(Some(Box::new({
            let (signal, events) = (signal(&mainloop), events.clone());
            move || {
                signal();
                // Also when the server goes away.
                let _ = events.send(Event::Audio);
            }
        })));
        context.connect(None, FlagSet::NOFLAGS, None).ok()?;
        mainloop.borrow_mut().lock();
        let started = mainloop.borrow_mut().start().is_ok();
        let mut server = Self { mainloop, context: Some(context), stuck: None };
        if started {
            let limit = Limit::new(&server.mainloop, REACHED);
            while !limit.is_over()
                && server.state().is_some_and(|s| !matches!(s, State::Ready | State::Failed | State::Terminated))
            {
                server.mainloop.borrow_mut().wait();
            }
        }
        let ready = started && server.state() == Some(State::Ready);
        if ready && let Some(context) = &mut server.context {
            context.set_subscribe_callback(Some(Box::new(move |_, _, _| {
                let _ = events.send(Event::Audio);
            })));
            let what = InterestMaskSet::SINK | InterestMaskSet::SOURCE | InterestMaskSet::SERVER;
            drop(context.subscribe(what, |_| ()));
        }
        server.mainloop.borrow_mut().unlock();
        ready.then_some(server)
    }

    fn state(&self) -> Option<State> {
        self.context.as_ref().map(Context::get_state)
    }

    fn is_good(&self) -> bool {
        self.mainloop.borrow_mut().lock();
        let good = self.state() == Some(State::Ready);
        self.mainloop.borrow_mut().unlock();
        good
    }

    fn is_stuck(&self) -> bool {
        self.stuck.is_some_and(|at| at.elapsed() < PAUSE)
    }

    /// Asks the server and waits until it answered, which it does by
    /// putting something into the cell. None when it fails or takes longer
    /// than [`ANSWERED`], and for [`PAUSE`] after that.
    fn ask<T, C: ?Sized>(
        &mut self,
        ask: impl FnOnce(&mut Context, Rc<RefCell<Option<T>>>, Box<dyn Fn()>) -> Operation<C>,
    ) -> Option<T> {
        if self.is_stuck() {
            return None;
        }
        self.mainloop.borrow_mut().lock();
        let answer = Rc::new(RefCell::new(None));
        let signal = signal(&self.mainloop);
        if let Some(context) = self.context.as_mut().filter(|c| c.get_state() == State::Ready) {
            let mut operation = ask(context, answer.clone(), Box::new(signal));
            let limit = Limit::new(&self.mainloop, ANSWERED);
            while !limit.is_over()
                && operation.get_state() == operation::State::Running
                && self.context.as_ref().is_some_and(|c| c.get_state() == State::Ready)
            {
                self.mainloop.borrow_mut().wait();
            }
            if operation.get_state() == operation::State::Running {
                operation.cancel();
                self.stuck = Some(Instant::now());
            }
        }
        let got = answer.borrow_mut().take();
        // Shared with the library's thread, so not dropped without the lock.
        drop(answer);
        self.mainloop.borrow_mut().unlock();
        got
    }

    /// Asks for something the server does or not. None when not.
    fn order<C: ?Sized>(
        &mut self,
        order: impl FnOnce(&mut Context, Box<dyn FnMut(bool)>) -> Operation<C>,
    ) -> Option<()> {
        let done = self.ask(|context, answer, signal| {
            order(
                context,
                Box::new(move |done| {
                    *answer.borrow_mut() = Some(done);
                    signal();
                }),
            )
        });
        done.filter(|&done| done).map(|_| ())
    }

    /// The names of the default output device and microphone.
    fn defaults(&mut self) -> Option<(Option<String>, Option<String>)> {
        self.ask(|context, answer, signal| {
            context.introspect().get_server_info(move |info| {
                let name = |n: &Option<std::borrow::Cow<str>>| n.as_ref().map(|n| n.to_string());
                *answer.borrow_mut() = Some((name(&info.default_sink_name), name(&info.default_source_name)));
                signal();
            })
        })
    }

    fn sinks(&mut self) -> Option<Vec<Device>> {
        self.ask(|context, answer, signal| {
            let mut all = Vec::new();
            context.introspect().get_sink_info_list(move |item| {
                if let Some(all) = collect(&mut all, item, sink) {
                    *answer.borrow_mut() = Some(all);
                    signal();
                }
            })
        })
    }

    fn sink(&mut self, name: &str) -> Option<Device> {
        let all = self.ask(|context, answer, signal| {
            let mut all = Vec::new();
            context.introspect().get_sink_info_by_name(name, move |item| {
                if let Some(all) = collect(&mut all, item, sink) {
                    *answer.borrow_mut() = Some(all);
                    signal();
                }
            })
        });
        all?.pop()
    }

    fn source(&mut self, name: &str) -> Option<Device> {
        let all = self.ask(|context, answer, signal| {
            let mut all = Vec::new();
            context.introspect().get_source_info_by_name(name, move |item| {
                if let Some(all) = collect(&mut all, item, source) {
                    *answer.borrow_mut() = Some(all);
                    signal();
                }
            })
        });
        all?.pop()
    }

    fn set_sink_volumes(&mut self, name: &str, volumes: &ChannelVolumes) -> Option<()> {
        self.order(|c, done| c.introspect().set_sink_volume_by_name(name, volumes, Some(done)))
    }

    fn mute_sink(&mut self, name: &str, on: bool) -> Option<()> {
        self.order(|c, done| c.introspect().set_sink_mute_by_name(name, on, Some(done)))
    }

    fn mute_source(&mut self, name: &str, on: bool) -> Option<()> {
        self.order(|c, done| c.introspect().set_source_mute_by_name(name, on, Some(done)))
    }

    fn set_default_sink(&mut self, name: &str) -> Option<()> {
        self.order(|c, mut done| c.set_default_sink(name, move |ok| done(ok)))
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.mainloop.borrow_mut().lock();
        if let Some(mut context) = self.context.take() {
            context.set_state_callback(None);
            context.set_subscribe_callback(None);
            context.disconnect();
        }
        self.mainloop.borrow_mut().unlock();
        self.mainloop.borrow_mut().stop();
    }
}

/// Wakes the thread that waits for an answer, called on the library's
/// thread. Only as long as the [`Server`] is there, which ends that thread.
fn signal(mainloop: &Rc<RefCell<Mainloop>>) -> impl Fn() + 'static {
    let mainloop = mainloop.as_ptr();
    // The waiting thread has the cell borrowed meanwhile; the lock of the
    // main loop is what keeps the two apart.
    move || unsafe { (*mainloop).signal(false) }
}

/// Adds an item of a list the server sends; the whole list at its end.
fn collect<T>(all: &mut Vec<Device>, item: ListResult<&T>, device: fn(&T) -> Device) -> Option<Vec<Device>> {
    match item {
        ListResult::Item(item) => {
            all.push(device(item));
            None
        }
        ListResult::End | ListResult::Error => Some(std::mem::take(all)),
    }
}

fn sink(info: &libpulse_binding::context::introspect::SinkInfo) -> Device {
    let text = |t: &Option<std::borrow::Cow<str>>| t.as_ref().map(|t| t.to_string()).unwrap_or_default();
    Device {
        name: text(&info.name),
        description: text(&info.description),
        volumes: info.volume,
        muted: info.mute,
        monitor: false,
    }
}

fn source(info: &libpulse_binding::context::introspect::SourceInfo) -> Device {
    let text = |t: &Option<std::borrow::Cow<str>>| t.as_ref().map(|t| t.to_string()).unwrap_or_default();
    Device {
        name: text(&info.name),
        description: text(&info.description),
        volumes: info.volume,
        muted: info.mute,
        monitor: info.monitor_of_sink.is_some(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percents_read_back() {
        for p in 0..=153 {
            assert_eq!(percent(volume(p)), p);
        }
        assert_eq!(volume(100), Volume::NORMAL);
    }

    #[test]
    fn the_balance_outlasts_0() {
        let channels = |values: &[u32]| {
            let mut volumes = ChannelVolumes::default();
            volumes.set(values.len() as u8, Volume::MUTED);
            for (channel, &p) in volumes.get_mut().iter_mut().zip(values) {
                *channel = volume(p);
            }
            volumes
        };
        let scaled = |now: &[u32], kept: Option<&[u32]>, to| {
            let volumes = balanced(&channels(now), kept.map(channels).as_ref(), volume(to)).unwrap();
            volumes.get().iter().map(|&v| percent(v)).collect::<Vec<_>>()
        };
        assert_eq!(scaled(&[40, 20], None, 60), [60, 30]);
        assert_eq!(scaled(&[40, 20], Some(&[10, 40]), 60), [60, 30]);
        assert_eq!(scaled(&[40, 20], None, 0), [0, 0]);
        assert_eq!(scaled(&[0, 0], Some(&[40, 20]), 60), [60, 30]);
        assert_eq!(scaled(&[0, 0], Some(&[0, 20]), 60), [0, 60]);
        // Nothing known, or the device has other channels by now.
        assert_eq!(scaled(&[0, 0], None, 60), [60, 60]);
        assert_eq!(scaled(&[0, 0], Some(&[40]), 60), [60, 60]);
    }

    #[test]
    fn a_turn_the_panel_uses_too_counts_once() {
        let level = |percent| Level { percent, muted: false };
        let (mut panel, start) = (Panel::default(), Instant::now());
        let at = |ms| start + Duration::from_millis(ms);
        // Nothing known yet.
        assert_eq!(panel.before("a", level(40), at(0)), level(40));
        assert_eq!(panel.heard("a", level(40), at(0)), None);
        // The panel is first, not heard of yet, and then heard of.
        assert_eq!(panel.before("a", level(45), at(1000)), level(40));
        assert_eq!(panel.heard("a", level(45), at(1000)), None);
        assert_eq!(panel.before("a", level(45), at(1020)), level(40));
        panel.turned("a", level(42), at(1020));
        // It is second.
        assert_eq!(panel.heard("a", level(42), at(1030)), None);
        assert_eq!(panel.heard("a", level(47), at(1040)), Some(level(42)));
        assert_eq!(panel.before("a", level(47), at(1050)), level(42));
        // A change by others much later stays, and is where a turn starts.
        assert_eq!(panel.heard("a", level(70), at(2000)), None);
        assert_eq!(panel.before("a", level(70), at(2500)), level(70));
        // Another device.
        panel.turned("a", level(72), at(2500));
        assert_eq!(panel.before("b", level(30), at(2510)), level(30));
        assert_eq!(panel.heard("b", level(30), at(2520)), None);
        assert_eq!(panel.heard("b", level(35), at(2530)), None);
    }

    #[test]
    fn an_answer_from_before_a_change_is_late() {
        let level = |percent| Level { percent, muted: false };
        let (mut late, start) = (Late::default(), Instant::now());
        let at = |ms| start + Duration::from_millis(ms);
        assert_eq!(late.read("a", level(50), at(0)), level(50));
        late.wrote("a", level(50), level(52), at(0));
        assert_eq!(late.read("a", level(50), at(10)), level(52));
        late.wrote("a", level(52), level(54), at(10));
        assert_eq!(late.read("a", level(50), at(20)), level(54));
        assert_eq!(late.read("a", level(52), at(20)), level(54));
        assert_eq!(late.read("a", level(54), at(20)), level(54));
        // Set elsewhere, another device, and back to it later on.
        assert_eq!(late.read("a", level(70), at(20)), level(70));
        assert_eq!(late.read("b", level(50), at(20)), level(50));
        assert_eq!(late.read("a", level(50), at(400)), level(50));
        // There and back again.
        late.wrote("a", level(54), level(56), at(500));
        late.wrote("a", level(56), level(54), at(510));
        assert_eq!(late.read("a", level(54), at(520)), level(54));
        assert_eq!(late.read("a", level(56), at(520)), level(54));
    }
}
