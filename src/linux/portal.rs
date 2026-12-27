//! The global hotkeys on Wayland, through the desktop portal. The desktop
//! asks the user about them and may give others than those in the settings.
//! It tells when one goes down and up; repeating it is up to this program.

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use zbus::blocking::connection::Builder;
use zbus::blocking::fdo::DBusProxy;
use zbus::blocking::{Connection, MessageIterator};
use zbus::message::{Message, Type};
use zbus::MatchRule;
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};

use super::Event;
use crate::config::Settings;
use crate::hotkey::Hotkey;
use crate::lang::Lang;
use crate::text;
use crate::ui::keys::Slot;

const PORTAL: &str = "org.freedesktop.portal.Desktop";
/// The names of the desktops' own parts of the portal start like this.
const BACKENDS: &str = "org.freedesktop.impl.portal.desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const SHORTCUTS: &str = "org.freedesktop.portal.GlobalShortcuts";
const BUS: &str = "org.freedesktop.DBus";
const OWNER_CHANGED: &str = "NameOwnerChanged";
const REQUEST: &str = "org.freedesktop.portal.Request";
const SESSION: &str = "org.freedesktop.portal.Session";
/// The keys of a hotkey in what the desktop tells about it.
const KEYS: &str = "trigger_description";
/// The answer to a request that the user turned down.
const CANCELLED: u32 = 1;
/// The name the desktop keeps the hotkeys under: that of the .desktop file.
pub const APP_ID: &str = "volumemouse-rs";
/// The portal is started when first asked, which takes a while.
const PATIENCE: Duration = Duration::from_secs(15);
/// The settings window says every half second that it waits for a key. It
/// may be gone once it stops.
const LENT: Duration = Duration::from_secs(2);
/// How long a portal that went away has to come back by itself. Asking
/// starts it then.
const GONE: Duration = Duration::from_secs(3);

const REPEAT_AFTER: Duration = Duration::from_millis(500);
const REPEAT_EVERY: Duration = Duration::from_millis(40);
/// Where the desktop does not tell that the key went up, it ends here:
/// from one end of the volume to the other by the smallest step.
const REPEATS: u32 = 100;

const COUNT: usize = Slot::ALL.len();
type Wanted = [Option<Hotkey>; COUNT];
/// Names of hotkeys, each with the keys the desktop gave it.
type Given = Vec<(String, String)>;

enum Told {
    /// The language is for the names the desktop shows the hotkeys by.
    Follow(Wanted, Lang),
    Lend(bool),
    Signal(Message),
}

/// How the hotkeys stand, for the settings window.
#[derive(Clone, Debug, Default, PartialEq)]
struct Bound {
    /// The desktop gives none at all, whatever is asked for.
    failed: bool,
    taken: [bool; COUNT],
    keys: [Option<String>; COUNT],
}

pub struct Hotkeys {
    tell: Sender<Told>,
    bound: Arc<Mutex<Bound>>,
}

impl Hotkeys {
    /// None where the desktop has no portal for hotkeys. May wait for the
    /// portal to start.
    pub fn new(events: Sender<Event>) -> Option<Self> {
        let connection = Builder::session().ok()?.method_timeout(PATIENCE).build().ok()?;
        let named = register(&connection);
        let version = connection
            .call_method(
                Some(PORTAL),
                PATH,
                Some("org.freedesktop.DBus.Properties"),
                "Get",
                &(SHORTCUTS, "version"),
            )
            .ok()?;
        // One iterator for both rules, so that all comes in order.
        let signals = MessageIterator::from(&connection);
        let bus = DBusProxy::new(&connection).ok()?;
        let signal = || MatchRule::builder().msg_type(Type::Signal);
        bus.add_match_rule(signal().sender(PORTAL).ok()?.build()).ok()?;
        let owner = signal()
            .sender(BUS)
            .and_then(|rule| rule.interface(BUS))
            .and_then(|rule| rule.member(OWNER_CHANGED))
            .and_then(|rule| rule.add_arg(PORTAL))
            .ok()?;
        bus.add_match_rule(owner.build()).ok()?;
        let backend = signal()
            .sender(BUS)
            .and_then(|rule| rule.interface(BUS))
            .and_then(|rule| rule.member(OWNER_CHANGED))
            .and_then(|rule| rule.arg0ns(BACKENDS))
            .ok()?;
        bus.add_match_rule(backend.build()).ok()?;
        let (tell, told) = mpsc::channel();
        let bound = Arc::new(Mutex::new(Bound::default()));
        let worker = Worker {
            connection,
            events,
            bound: bound.clone(),
            wanted: [None; COUNT],
            lang: Lang::En,
            step: Step::Idle,
            made: 0,
            owner: sender(&version),
            named,
            again: None,
            lost: None,
            lent: None,
            held: None,
        };
        let thread = |name: &str| std::thread::Builder::new().name(name.into());
        thread("hotkeys").spawn(move || worker.run(&told)).ok()?;
        let heard = tell.clone();
        thread("portal")
            .spawn(move || {
                let signals = signals.flatten().filter(|m| m.message_type() == Type::Signal);
                for signal in signals {
                    if heard.send(Told::Signal(signal)).is_err() {
                        return;
                    }
                }
            })
            .ok()?;
        Some(Self { tell, bound })
    }

    /// Asks the desktop for the hotkeys in `settings`, if they changed. With
    /// another language alone they keep their names until then: asking may
    /// open a window of the desktop's.
    pub fn follow(&self, settings: &Settings) {
        let lang = super::language(settings);
        let mut settings = *settings;
        let wanted = Slot::ALL.map(|slot| *slot.hotkey(&mut settings));
        let _ = self.tell.send(Told::Follow(wanted, lang));
    }

    /// While `on`, hotkeys do nothing: the settings window waits for a key.
    /// They work again [`LENT`] after it last said so.
    pub fn lend(&self, on: bool) {
        let _ = self.tell.send(Told::Lend(on));
    }

    /// Whether the desktop gives hotkeys, as far as is known: also while it
    /// is asked, and while a portal that went away may come back.
    pub fn works(&self) -> bool {
        !self.bound.lock().unwrap().failed
    }

    /// The hotkeys the desktop did not give while it gave others or could
    /// have, by place in [`Slot::ALL`].
    pub fn taken(&self) -> [bool; COUNT] {
        self.bound.lock().unwrap().taken
    }

    /// The keys the desktop gave, in its own words. They may differ from
    /// those in the settings.
    pub fn bound(&self) -> [Option<String>; COUNT] {
        self.bound.lock().unwrap().keys.clone()
    }
}

/// How far asking the desktop went.
enum Step {
    Idle,
    /// Waits for the answer to this request for a session.
    Opening(OwnedObjectPath),
    /// Waits for the hotkeys the desktop has from before.
    Listing { session: OwnedObjectPath, request: OwnedObjectPath },
    /// Waits for the desktop or the user to agree to the hotkeys.
    Binding { session: OwnedObjectPath, request: OwnedObjectPath },
    Bound { session: OwnedObjectPath },
}

/// A hotkey held down.
struct Holding {
    slot: Slot,
    again: Instant,
    left: u32,
}

struct Worker {
    connection: Connection,
    events: Sender<Event>,
    bound: Arc<Mutex<Bound>>,
    wanted: Wanted,
    lang: Lang,
    step: Step,
    /// How many requests were made, to name the next.
    made: u32,
    /// The connection of the portal that has the session. Empty when it went
    /// away, as another does not know this program yet.
    owner: String,
    /// Whether that portal knows the program by its name.
    named: bool,
    /// When to ask a portal that went away again.
    again: Option<Instant>,
    /// When a portal that went away while it was asked counts as failed.
    lost: Option<Instant>,
    /// Until when the hotkeys do nothing.
    lent: Option<Instant>,
    held: Option<Holding>,
}

impl Worker {
    /// Until the program ends.
    fn run(mut self, told: &Receiver<Told>) {
        loop {
            let repeat = self.held.as_ref().map(|h| h.again);
            let next = match [repeat, self.again, self.lost].into_iter().flatten().min() {
                Some(at) => told.recv_timeout(at.saturating_duration_since(Instant::now())),
                None => told.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match next {
                Ok(Told::Follow(wanted, lang)) => {
                    self.lang = lang;
                    // Once it failed, any change of the settings tries again.
                    if wanted != self.wanted || self.bound.lock().unwrap().failed {
                        let had = self.wanted.iter().any(Option::is_some);
                        self.wanted = wanted;
                        self.start_over(had);
                    }
                }
                Ok(Told::Lend(on)) => {
                    self.lent = on.then(|| Instant::now() + LENT);
                    self.held = None;
                }
                Ok(Told::Signal(signal)) => {
                    let _ = self.heard(&signal);
                }
                Err(RecvTimeoutError::Timeout) if self.again.is_some_and(|at| at <= Instant::now()) => {
                    self.start_over(false);
                }
                Err(RecvTimeoutError::Timeout) if self.lost.is_some_and(|at| at <= Instant::now()) => {
                    self.lost = None;
                    self.failed();
                }
                Err(RecvTimeoutError::Timeout) => self.repeat(),
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    /// Lets go of the hotkeys and asks for those wanted now; `had` is whether
    /// the desktop may have any from before. A session takes hotkeys only
    /// once, so there is a new one each time.
    fn start_over(&mut self, had: bool) {
        self.held = None;
        self.again = None;
        self.lost = None;
        match std::mem::replace(&mut self.step, Step::Idle) {
            Step::Idle => {}
            Step::Opening(request) => self.close(&request, REQUEST),
            Step::Listing { session, request } | Step::Binding { session, request } => {
                self.close(&request, REQUEST);
                self.close(&session, SESSION);
            }
            Step::Bound { session } => self.close(&session, SESSION),
        }
        self.note(Bound::default());
        // With none wanted, there is only what the desktop has to forget.
        if !had && self.wanted.iter().all(Option::is_none) {
            return;
        }
        if self.owner.is_empty() {
            self.named = register(&self.connection);
        }
        let token = self.token();
        let session = session_name(self.named, self.made);
        let options = HashMap::from([
            ("handle_token", Value::from(token.as_str())),
            ("session_handle_token", Value::from(session.as_str())),
        ]);
        let reply = self.connection.call_method(
            Some(PORTAL),
            PATH,
            Some(SHORTCUTS),
            "CreateSession",
            &(options,),
        );
        if let Ok(reply) = &reply {
            self.owner = sender(reply);
        }
        match self.asked(reply) {
            Some(request) => self.step = Step::Opening(request),
            None => self.failed(),
        }
    }

    fn token(&mut self) -> String {
        self.made += 1;
        format!("volumemouse_rs_{}", self.made)
    }

    /// The path of a request just made, which a signal answers later.
    fn asked(&self, reply: zbus::Result<Message>) -> Option<OwnedObjectPath> {
        reply
            .and_then(|reply| reply.body().deserialize())
            .inspect_err(|e| eprintln!("volumemouse-rs: no hotkeys from the desktop: {e}"))
            .ok()
    }

    fn close(&self, path: &OwnedObjectPath, interface: &str) {
        // One already answered or closed is gone.
        let _ = self.connection.call_method(Some(PORTAL), &**path, Some(interface), "Close", &());
    }

    /// Looks first at what the desktop has: Plasma opens its settings each
    /// time it is asked to bind, which would be at every sign-in.
    fn list(&mut self, session: OwnedObjectPath) {
        let token = self.token();
        let options = HashMap::from([("handle_token", Value::from(token.as_str()))]);
        let reply = self.connection.call_method(
            Some(PORTAL),
            PATH,
            Some(SHORTCUTS),
            "ListShortcuts",
            &(&*session, options),
        );
        match self.asked(reply) {
            Some(request) => self.step = Step::Listing { session, request },
            None => self.bind(session),
        }
    }

    fn bind(&mut self, session: OwnedObjectPath) {
        let token = self.token();
        let asked: Vec<(String, HashMap<&str, Value>)> = Slot::ALL
            .into_iter()
            .zip(self.wanted)
            .filter_map(|(slot, wanted)| {
                let hotkey = wanted?;
                let about = HashMap::from([
                    ("description", Value::from(slot.name(text::of(self.lang)))),
                    ("preferred_trigger", Value::from(trigger(hotkey))),
                ]);
                Some((id(slot, hotkey), about))
            })
            .collect();
        let options = HashMap::from([("handle_token", Value::from(token.as_str()))]);
        let reply = self.connection.call_method(
            Some(PORTAL),
            PATH,
            Some(SHORTCUTS),
            "BindShortcuts",
            &(&*session, asked, "", options),
        );
        match self.asked(reply) {
            Some(request) => self.step = Step::Binding { session, request },
            None => {
                self.close(&session, SESSION);
                self.failed();
            }
        }
    }

    fn heard(&mut self, signal: &Message) -> zbus::Result<()> {
        let header = signal.header();
        let (Some(path), Some(name)) = (header.path(), header.member()) else {
            return Ok(());
        };
        if !is_from(&sender(signal), name, &self.owner) {
            return Ok(());
        }
        let body = signal.body();
        match name.as_str() {
            "Response" => {
                let (code, results): (u32, HashMap<String, OwnedValue>) = body.deserialize()?;
                self.answered(path, code, results);
            }
            "Activated" => {
                let (session, id, _, _): (OwnedObjectPath, String, u64, HashMap<String, OwnedValue>) =
                    body.deserialize()?;
                if self.is_ours(&session)
                    && let Some(slot) = slot(&self.wanted, &id)
                {
                    self.pressed(slot);
                }
            }
            "Deactivated" => {
                let (session, id, _, _): (OwnedObjectPath, String, u64, HashMap<String, OwnedValue>) =
                    body.deserialize()?;
                if self.is_ours(&session) {
                    let up = slot(&self.wanted, &id);
                    self.held.take_if(|h| Some(h.slot) == up);
                }
            }
            "ShortcutsChanged" => {
                type Told = Vec<(String, HashMap<String, OwnedValue>)>;
                let (session, shortcuts): (OwnedObjectPath, Told) = body.deserialize()?;
                if self.is_ours(&session) {
                    let keys = |about: HashMap<String, OwnedValue>| {
                        <&str>::try_from(&**about.get(KEYS)?).ok().map(str::to_string)
                    };
                    let given = shortcuts.into_iter().filter_map(|(id, about)| Some((id, keys(about)?)));
                    self.note(bound(&self.wanted, &given.collect()));
                }
            }
            OWNER_CHANGED => {
                let (name, old, new): (String, String, String) = body.deserialize()?;
                if name == PORTAL {
                    self.moved(turn(&self.owner, &old, &new));
                } else if name.starts_with(BACKENDS) && !old.is_empty() && self.has_session() {
                    // The hotkeys may have gone with it, which the portal
                    // does not tell. Asking starts it again.
                    self.held = None;
                    self.again = Some(Instant::now() + GONE);
                }
            }
            "Closed" if self.is_ours(path) => {
                self.step = Step::Idle;
                self.failed();
            }
            _ => {}
        }
        Ok(())
    }

    /// The session went with its portal, so there is nothing to close.
    fn moved(&mut self, turn: Turn) {
        if turn == Turn::Same {
            return;
        }
        self.owner.clear();
        self.held = None;
        let had = matches!(std::mem::replace(&mut self.step, Step::Idle), Step::Bound { .. });
        match turn {
            Turn::New => self.start_over(false),
            // Most often it is back in a moment, too soon to tell the user.
            _ if had => self.again = Some(Instant::now() + GONE),
            // It may have ended over what was asked: not again by itself.
            _ => self.lost = Some(Instant::now() + GONE),
        }
    }

    fn has_session(&self) -> bool {
        matches!(self.step, Step::Bound { .. })
    }

    fn is_ours(&self, path: &ObjectPath) -> bool {
        matches!(&self.step, Step::Bound { session } if session.as_str() == path.as_str())
    }

    fn answered(&mut self, path: &ObjectPath, code: u32, results: HashMap<String, OwnedValue>) {
        match std::mem::replace(&mut self.step, Step::Idle) {
            Step::Opening(request) if request.as_str() == path.as_str() => {
                // A string, by an old mistake of the portal's.
                let session = results.get("session_handle").and_then(|v| match &**v {
                    Value::Str(s) => ObjectPath::try_from(s.as_str()).ok().map(OwnedObjectPath::from),
                    Value::ObjectPath(p) => Some(p.to_owned().into()),
                    _ => None,
                });
                match session.filter(|_| code == 0) {
                    Some(session) => self.list(session),
                    None => self.failed(),
                }
            }
            Step::Listing { session, request } if request.as_str() == path.as_str() => {
                match results.get("shortcuts").and_then(|v| given(v)).filter(|_| code == 0) {
                    Some(given) if has_just(&self.wanted, &given) => {
                        self.step = Step::Bound { session };
                        self.note(bound(&self.wanted, &given));
                    }
                    _ => self.bind(session),
                }
            }
            Step::Binding { session, request } if request.as_str() == path.as_str() => {
                match results.get("shortcuts").and_then(|v| given(v)).filter(|_| code == 0) {
                    Some(given) => {
                        self.step = Step::Bound { session };
                        self.note(bound(&self.wanted, &given));
                    }
                    None => {
                        self.close(&session, SESSION);
                        // The user said no, which is no fault to tell of.
                        if code != CANCELLED {
                            self.failed();
                        }
                    }
                }
            }
            other => self.step = other,
        }
    }

    /// None of the hotkeys was given, and not for what they are.
    fn failed(&mut self) {
        self.held = None;
        self.note(none(&self.wanted));
    }

    fn note(&self, now: Bound) {
        let changed = {
            let mut bound = self.bound.lock().unwrap();
            let changed = *bound != now;
            *bound = now;
            changed
        };
        if changed {
            let _ = self.events.send(Event::HotkeysChanged);
        }
    }

    fn pressed(&mut self, slot: Slot) {
        // Some desktops say it again while the key is held.
        if is_lent(self.lent, Instant::now()) || self.held.as_ref().is_some_and(|h| h.slot == slot) {
            return;
        }
        let _ = self.events.send(Event::Hotkey(slot));
        self.held = matches!(slot, Slot::Up | Slot::Down).then(|| Holding {
            slot,
            again: Instant::now() + REPEAT_AFTER,
            left: REPEATS,
        });
    }

    fn repeat(&mut self) {
        if let Some(h) = &mut self.held {
            let _ = self.events.send(Event::Hotkey(h.slot));
            h.again = Instant::now() + REPEAT_EVERY;
            h.left -= 1;
        }
        self.held.take_if(|h| h.left == 0);
    }
}

/// Names this program to the portal, which does not know one the desktop did
/// not start itself. It has to be the first call to a portal. Without its
/// .desktop file installed, or with an older portal, it stays without. True
/// when the portal took the name.
fn register(connection: &Connection) -> bool {
    let none: HashMap<&str, Value> = HashMap::new();
    let named = connection.call_method(
        Some(PORTAL),
        PATH,
        Some("org.freedesktop.host.portal.Registry"),
        "Register",
        &(APP_ID, none),
    );
    named.is_ok()
}

/// The name of the session for the `made`th request. A desktop that knows the
/// program by no other name keeps its hotkeys under this one, so it has to
/// stay the same there. Elsewhere it is a new one each time: after its portal
/// was killed, Plasma still has the old session and gives none of that name.
fn session_name(named: bool, made: u32) -> String {
    if named { format!("volumemouse_rs_{made}") } else { "volumemouse_rs".to_string() }
}

/// The connection a message came from.
fn sender(message: &Message) -> String {
    message.header().sender().map(|name| name.to_string()).unwrap_or_default()
}

/// Whether a signal of this name comes from who is to send it: the bus or
/// the `portal`. Anyone on the bus can send it to this program, whatever the
/// match rules say.
fn is_from(sender: &str, signal: &str, portal: &str) -> bool {
    sender == if signal == OWNER_CHANGED { BUS } else { portal } && !sender.is_empty()
}

/// What a new owner of the portal's name means for the session.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Turn {
    Same,
    Gone,
    New,
}

/// `known` has the session, or is empty. What the bus tells while a call
/// waits is heard after its answer, so `known` may be the new one already.
fn turn(known: &str, old: &str, new: &str) -> Turn {
    if new.is_empty() {
        if old == known { Turn::Gone } else { Turn::Same }
    } else if new == known {
        Turn::Same
    } else {
        Turn::New
    }
}

fn is_lent(until: Option<Instant>, now: Instant) -> bool {
    until.is_some_and(|until| now < until)
}

/// A hotkey's name at the desktop. The desktop keeps the keys the user
/// chose for a name and then no longer looks at those asked for, so others
/// in the settings need another name.
fn id(slot: Slot, hotkey: Hotkey) -> String {
    format!("{slot:?} {hotkey}")
}

/// Which of the hotkeys wanted has this name. The desktop may have others
/// from before.
fn slot(wanted: &Wanted, name: &str) -> Option<Slot> {
    let mut all = Slot::ALL.into_iter().zip(wanted);
    all.find_map(|(slot, hotkey)| (id(slot, (*hotkey)?) == name).then_some(slot))
}

/// Whether the desktop has the hotkeys wanted and no others.
fn has_just(wanted: &Wanted, given: &Given) -> bool {
    given.len() == wanted.iter().flatten().count()
        && given.iter().all(|(id, _)| slot(wanted, id).is_some())
}

/// The hotkeys in the answer to a request.
fn given(answer: &Value) -> Option<Given> {
    let Value::Array(all) = answer else {
        return None;
    };
    let one = |v: &Value| {
        let Value::Structure(s) = v else {
            return None;
        };
        let [Value::Str(id), Value::Dict(about)] = s.fields() else {
            return None;
        };
        let keys: Option<&str> = about.get(&KEYS).ok()?;
        Some((id.to_string(), keys.unwrap_or_default().to_string()))
    };
    Some(all.iter().filter_map(one).collect())
}

/// What the desktop's answer means for each hotkey wanted.
fn bound(wanted: &Wanted, given: &Given) -> Bound {
    let mut now = Bound::default();
    for (id, keys) in given.iter().filter(|(_, keys)| !keys.is_empty()) {
        if let Some(at) = Slot::ALL.iter().position(|s| Some(*s) == slot(wanted, id)) {
            now.keys[at] = Some(keys.clone());
        }
    }
    for (at, wanted) in wanted.iter().enumerate() {
        now.taken[at] = wanted.is_some() && now.keys[at].is_none();
    }
    now
}

/// How the hotkeys stand when the desktop gives none. Without any wanted,
/// that is no failure.
fn none(wanted: &Wanted) -> Bound {
    Bound { failed: wanted.iter().any(Option::is_some), ..Bound::default() }
}

/// A hotkey as the XDG shortcuts specification writes it: modifiers and
/// the name of a keysym.
fn trigger(hotkey: Hotkey) -> String {
    let modifiers = [
        (hotkey.ctrl, "CTRL+"),
        (hotkey.alt, "ALT+"),
        (hotkey.shift, "SHIFT+"),
        (hotkey.win, "LOGO+"),
    ];
    let mut text: String = modifiers.into_iter().filter(|(on, _)| *on).map(|(_, m)| m).collect();
    // Without modifiers, a hotkey prints as its key.
    let key = Hotkey { ctrl: false, alt: false, shift: false, win: false, ..hotkey }.to_string();
    let keysym = match key.as_str() {
        "Space" => "space",
        "PageUp" => "Page_Up",
        "PageDown" => "Page_Down",
        ";" => "semicolon",
        "=" => "equal",
        "," => "comma",
        "-" => "minus",
        "." => "period",
        "/" => "slash",
        "`" => "grave",
        "[" => "bracketleft",
        "\\" => "backslash",
        "]" => "bracketright",
        "'" => "apostrophe",
        letter if letter.len() == 1 => &letter.to_ascii_lowercase(),
        same => same,
    };
    text.push_str(keysym);
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hotkey(text: &str) -> Hotkey {
        Hotkey::parse(text).unwrap()
    }

    #[test]
    fn triggers() {
        for (text, expected) in [
            ("Ctrl+Alt+Up", "CTRL+ALT+Up"),
            ("Up", "Up"),
            ("Shift+Down", "SHIFT+Down"),
            ("A", "a"),
            ("Win+Shift+M", "SHIFT+LOGO+m"),
            ("Ctrl+Alt+Shift+Win+PageDown", "CTRL+ALT+SHIFT+LOGO+Page_Down"),
            ("F9", "F9"),
            ("Ctrl+5", "CTRL+5"),
            ("Alt+;", "ALT+semicolon"),
            ("Ctrl+Space", "CTRL+space"),
        ] {
            assert_eq!(trigger(hotkey(text)), expected);
        }
    }

    #[test]
    fn every_key_has_a_keysym() {
        for vk in 0x20..=0x87 {
            let h = Hotkey { ctrl: true, alt: false, shift: false, win: false, vk };
            if Hotkey::parse(&h.to_string()) == Some(h) {
                let text = trigger(h);
                let key = text.strip_prefix("CTRL+").unwrap();
                assert!(key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'), "{text}");
            }
        }
    }

    #[test]
    fn lent_until_it_is_not_said_again() {
        let now = Instant::now();
        assert!(!is_lent(None, now));
        assert!(is_lent(Some(now + LENT), now));
        assert!(!is_lent(Some(now + LENT), now + LENT));
    }

    #[test]
    fn portals_come_and_go() {
        // It ends, and another starts.
        assert_eq!(turn(":1.5", ":1.5", ""), Turn::Gone);
        assert_eq!(turn("", "", ":1.9"), Turn::New);
        // Another takes its place at once.
        assert_eq!(turn(":1.5", ":1.5", ":1.9"), Turn::New);
        // Heard late: the session is with the new one already.
        assert_eq!(turn(":1.9", ":1.5", ""), Turn::Same);
        assert_eq!(turn(":1.9", "", ":1.9"), Turn::Same);
        // One that never had a session.
        assert_eq!(turn("", ":1.9", ""), Turn::Same);
    }

    #[test]
    fn signals_of_others_are_not_heard() {
        assert!(is_from(":1.5", "Activated", ":1.5"));
        assert!(!is_from(":1.6", "Activated", ":1.5"));
        assert!(!is_from(BUS, "Activated", ":1.5"));
        assert!(is_from(BUS, OWNER_CHANGED, ":1.5"));
        assert!(!is_from(":1.5", OWNER_CHANGED, ":1.5"));
        // No portal is known.
        assert!(!is_from("", "Activated", ""));
        assert!(is_from(BUS, OWNER_CHANGED, ""));
    }

    #[test]
    fn sessions_have_new_names_where_they_can() {
        assert_ne!(session_name(true, 1), session_name(true, 2));
        assert_eq!(session_name(false, 1), session_name(false, 2));
    }

    #[test]
    fn names_of_what_is_wanted() {
        let wanted = [Some(hotkey("F1")), Some(hotkey("F2")), None, None, None];
        let named = |slot, key: &str| id(slot, hotkey(key));
        assert_eq!(slot(&wanted, &named(Slot::Up, "F1")), Some(Slot::Up));
        assert_eq!(slot(&wanted, &named(Slot::Down, "F2")), Some(Slot::Down));
        // The one from before the setting changed, and one taken out.
        assert_eq!(slot(&wanted, &named(Slot::Up, "F3")), None);
        assert_eq!(slot(&wanted, &named(Slot::Mute, "F1")), None);

        let give = |all: &[(Slot, &str)]| -> Given {
            all.iter().map(|(s, key)| (named(*s, key), String::new())).collect()
        };
        assert!(has_just(&wanted, &give(&[(Slot::Down, "F2"), (Slot::Up, "F1")])));
        assert!(!has_just(&wanted, &give(&[(Slot::Up, "F1")])));
        assert!(!has_just(&wanted, &give(&[(Slot::Up, "F1"), (Slot::Down, "F3")])));
        assert!(!has_just(&wanted, &give(&[(Slot::Up, "F1"), (Slot::Down, "F2"), (Slot::Mute, "F4")])));
        assert!(has_just(&[None; COUNT], &Vec::new()));
    }

    #[test]
    fn what_the_desktop_gave() {
        let wanted = [Some(hotkey("F1")), Some(hotkey("F2")), None, Some(hotkey("F4")), None];
        let given = vec![
            (id(Slot::Up, hotkey("F1")), "Meta+F1".to_string()),
            (id(Slot::Down, hotkey("F2")), String::new()),
        ];
        let now = bound(&wanted, &given);
        assert_eq!(now.taken, [false, true, false, true, false]);
        assert_eq!(now.keys[0].as_deref(), Some("Meta+F1"));
        assert_eq!(now.keys[1..], [None, None, None, None]);
        assert_eq!(bound(&wanted, &Vec::new()).taken, [true, true, false, true, false]);
        assert!(!now.failed);
    }

    #[test]
    fn a_portal_that_fails_is_no_other_program() {
        let wanted = [Some(hotkey("F1")), None, None, None, None];
        assert_eq!(none(&wanted), Bound { failed: true, ..Bound::default() });
        assert_eq!(none(&[None; COUNT]), Bound::default());
    }
}
