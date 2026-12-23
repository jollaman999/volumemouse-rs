//! The global hotkeys on Wayland, through the desktop portal. The desktop
//! asks the user about them and may give others than those in the settings.
//! It tells when one goes down and up; repeating it is up to this program.

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use zbus::blocking::connection::Builder;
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
const PATH: &str = "/org/freedesktop/portal/desktop";
const SHORTCUTS: &str = "org.freedesktop.portal.GlobalShortcuts";
const REQUEST: &str = "org.freedesktop.portal.Request";
const SESSION: &str = "org.freedesktop.portal.Session";
/// The keys of a hotkey in what the desktop tells about it.
const KEYS: &str = "trigger_description";
/// The name the desktop keeps the hotkeys under: that of the .desktop file.
pub const APP_ID: &str = "volumemouse-rs";
/// The portal is started when first asked, which takes a while.
const PATIENCE: Duration = Duration::from_secs(15);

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
        // Names a program the desktop did not start itself. Without its
        // .desktop file installed, or with an older portal, it stays without.
        let none: HashMap<&str, Value> = HashMap::new();
        let _ = connection.call_method(
            Some(PORTAL),
            PATH,
            Some("org.freedesktop.host.portal.Registry"),
            "Register",
            &(APP_ID, none),
        );
        connection
            .call_method(
                Some(PORTAL),
                PATH,
                Some("org.freedesktop.DBus.Properties"),
                "Get",
                &(SHORTCUTS, "version"),
            )
            .ok()?;
        let rule = MatchRule::builder().msg_type(Type::Signal).sender(PORTAL).ok()?.build();
        let signals = MessageIterator::for_match_rule(rule, &connection, Some(64)).ok()?;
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
            lent: false,
            held: None,
        };
        let thread = |name: &str| std::thread::Builder::new().name(name.into());
        thread("hotkeys").spawn(move || worker.run(&told)).ok()?;
        let heard = tell.clone();
        thread("portal")
            .spawn(move || {
                for signal in signals.flatten() {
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
    pub fn lend(&self, on: bool) {
        let _ = self.tell.send(Told::Lend(on));
    }

    /// The hotkeys the desktop did not give, by place in [`Slot::ALL`].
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
    lent: bool,
    held: Option<Holding>,
}

impl Worker {
    /// Until the program ends.
    fn run(mut self, told: &Receiver<Told>) {
        loop {
            let next = match &self.held {
                Some(h) => told.recv_timeout(h.again.saturating_duration_since(Instant::now())),
                None => told.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match next {
                Ok(Told::Follow(wanted, lang)) => {
                    self.lang = lang;
                    if wanted != self.wanted {
                        let had = self.wanted.iter().any(Option::is_some);
                        self.wanted = wanted;
                        self.start_over(had);
                    }
                }
                Ok(Told::Lend(on)) => {
                    self.lent = on;
                    self.held = None;
                }
                Ok(Told::Signal(signal)) => {
                    let _ = self.heard(&signal);
                }
                Err(RecvTimeoutError::Timeout) => self.repeat(),
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    /// Lets go of the hotkeys and asks for those wanted now; `had` is whether
    /// any were wanted before. A session
    /// takes hotkeys only once, so there is a new one each time.
    fn start_over(&mut self, had: bool) {
        self.held = None;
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
        let token = self.token();
        let options = HashMap::from([
            ("handle_token", Value::from(token.as_str())),
            // Desktops that know the program by no other name keep its
            // hotkeys under this one.
            ("session_handle_token", Value::from("volumemouse_rs")),
        ]);
        let reply = self.connection.call_method(
            Some(PORTAL),
            PATH,
            Some(SHORTCUTS),
            "CreateSession",
            &(options,),
        );
        match self.asked(reply) {
            Some(request) => self.step = Step::Opening(request),
            None => self.refused(),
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
                self.refused();
            }
        }
    }

    fn heard(&mut self, signal: &Message) -> zbus::Result<()> {
        let header = signal.header();
        let (Some(path), Some(name)) = (header.path(), header.member()) else {
            return Ok(());
        };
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
            "Closed" if self.is_ours(path) => {
                self.step = Step::Idle;
                self.refused();
            }
            _ => {}
        }
        Ok(())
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
                    None => self.refused(),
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
                        self.refused();
                    }
                }
            }
            other => self.step = other,
        }
    }

    /// None of the hotkeys was given.
    fn refused(&mut self) {
        self.held = None;
        self.note(bound(&self.wanted, &Vec::new()));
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
        if self.lent || self.held.as_ref().is_some_and(|h| h.slot == slot) {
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
    fn names_of_what_is_wanted() {
        let wanted = [Some(hotkey("F1")), Some(hotkey("F2")), None, None, None];
        let named = |slot, key| id(slot, hotkey(key));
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
    }
}
