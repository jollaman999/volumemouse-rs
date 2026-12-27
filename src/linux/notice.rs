//! Messages of the desktop, some with a button. Each is shown from a thread
//! of its own, so a slow or missing notification server holds up nothing.

use std::collections::HashMap;
use std::num::NonZeroUsize;
use std::sync::mpsc::Sender;
use std::time::Duration;

use zbus::connection::Builder;
use zbus::message::Type;
use zbus::{Connection, MatchRule, Message, MessageStream, Variant};

use super::Event;
use super::bus::{self, block_on};
use super::tray::Choice;

const SERVER: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
const NAME: &str = "volumemouse-rs";
/// The button's name in what the server tells.
const BUTTON: &str = "button";
/// The name of a click on the message itself, all that some servers have,
/// such as mako. Most show no button for it.
const CLICK: &str = "default";
/// The server that shows a button for the click too.
const XFCE: &str = "Xfce Notify Daemon";
const PATIENCE: Duration = Duration::from_secs(5);

pub struct Notice {
    pub title: String,
    pub body: String,
    pub button: Option<Button>,
}

pub struct Button {
    pub label: String,
    /// What pressing it does, the same as in the menu.
    pub choice: Choice,
    /// The body where the server shows no buttons.
    pub without: String,
}

impl Notice {
    /// Shows it, and has the main thread do what its button is for.
    pub fn show(self, events: Sender<Event>) {
        std::thread::spawn(move || {
            if let Ok(Some(choice)) = self.ask() {
                let _ = events.send(Event::Menu(choice));
            }
        });
    }

    /// Shows it and waits until it is there, for at most a while.
    pub fn show_now(self) {
        let _ = connect().and_then(|bus| self.send(&bus, &[], ""));
    }

    /// Shows it and waits until the button is pressed, which gives its
    /// choice, or the message is gone.
    fn ask(self) -> zbus::Result<Option<Choice>> {
        let bus = connect()?;
        // Before it is shown, so that nothing is missed.
        let rule = MatchRule::builder().msg_type(Type::Signal).interface(SERVER).path(PATH).build()?;
        let signals = bus::Each(block_on(MessageStream::for_match_rule(rule, &bus, NonZeroUsize::new(64)))?);
        let able: Vec<String> =
            call(&bus, "GetCapabilities", &()).and_then(|r| r.body().deserialize()).unwrap_or_default();
        let (name, _, _, _): (String, String, String, String) =
            call(&bus, "GetServerInformation", &()).and_then(|r| r.body().deserialize()).unwrap_or_default();
        let sent = self.send(&bus, &able, &name)?;
        let id: u32 = sent.body().deserialize()?;
        let Some(button) = self.button.filter(|_| has(&able, "actions")) else {
            return Ok(None);
        };
        let server = sent.header().sender().map(ToString::to_string);
        for signal in signals {
            let signal = signal?;
            let header = signal.header();
            // Anyone on the bus could say it was pressed.
            if header.sender().map(ToString::to_string) != server {
                continue;
            }
            let body = signal.body();
            match header.member().map(|m| m.as_str()) {
                Some("ActionInvoked") => {
                    let (of, action): (u32, String) = body.deserialize()?;
                    if of == id && [BUTTON, CLICK].contains(&action.as_str()) {
                        return Ok(Some(button.choice));
                    }
                }
                Some("NotificationClosed") => {
                    let (of, _): (u32, u32) = body.deserialize()?;
                    if of == id {
                        return Ok(None);
                    }
                }
                _ => {}
            }
        }
        Ok(None)
    }

    fn send(&self, bus: &Connection, able: &[String], server: &str) -> zbus::Result<Message> {
        let hints = HashMap::from([("desktop-entry", Variant::from(NAME))]);
        let (body, actions) = (self.text(able), self.actions(able, server));
        call(bus, "Notify", &(NAME, 0u32, NAME, self.title.as_str(), body, actions, hints, -1i32))
    }

    /// What can be pressed, each with its label.
    fn actions(&self, able: &[String], server: &str) -> Vec<&str> {
        match &self.button {
            Some(button) if has(able, "actions") && server == XFCE => vec![CLICK, &button.label],
            Some(button) if has(able, "actions") => vec![CLICK, &button.label, BUTTON, &button.label],
            _ => Vec::new(),
        }
    }

    /// The body for a server that is `able` to do these things.
    fn text(&self, able: &[String]) -> String {
        let text = match &self.button {
            Some(button) if !has(able, "actions") => &button.without,
            _ => &self.body,
        };
        if has(able, "body-markup") {
            text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
        } else {
            text.clone()
        }
    }
}

fn connect() -> zbus::Result<Connection> {
    bus::open(Builder::session().method_timeout(PATIENCE))
}

fn call<B>(bus: &Connection, method: &str, body: &B) -> zbus::Result<Message>
where
    B: zbus::export::serde::Serialize + zbus::DynamicType,
{
    block_on(bus.call_method(Some(SERVER), PATH, Some(SERVER), method, body))
}

fn has(able: &[String], what: &str) -> bool {
    able.iter().any(|a| a == what)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_body_and_actions_for_each_server() {
        let button = Button {
            label: "Open".into(),
            choice: Choice::OpenDownloads,
            without: "a < b\nhttps://example.com/?a&b".into(),
        };
        let mut notice = Notice { title: "Failed".into(), body: "a < b".into(), button: Some(button) };
        let able = |what: &[&str]| what.iter().map(ToString::to_string).collect::<Vec<_>>();
        assert_eq!(notice.text(&able(&["body", "actions"])), "a < b");
        assert_eq!(notice.text(&able(&["actions", "body-markup"])), "a &lt; b");
        assert_eq!(notice.text(&[]), "a < b\nhttps://example.com/?a&b");
        assert_eq!(notice.text(&able(&["body-markup"])), "a &lt; b\nhttps://example.com/?a&amp;b");
        assert_eq!(notice.actions(&able(&["actions"]), "mako"), ["default", "Open", "button", "Open"]);
        assert_eq!(notice.actions(&able(&["actions"]), XFCE), ["default", "Open"]);
        assert!(notice.actions(&able(&["body"]), XFCE).is_empty());
        notice.button = None;
        assert!(notice.actions(&able(&["actions"]), "").is_empty());
        assert_eq!(notice.text(&[]), "a < b");
    }
}
