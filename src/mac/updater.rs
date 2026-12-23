//! Offers a new version in the menu and starts it once it is in place. No
//! notifications: macOS would ask the user to allow them.

use std::cell::{Cell, OnceCell, RefCell};
use std::process::{Command, Stdio};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use objc2::MainThreadMarker;
use objc2_app_kit::NSApplication;
use objc2_foundation::NSBundle;

use super::logic::{self, Update};
use super::{app, menu, settings};
use crate::update::{Event, RELEASES_PAGE, Release, Watch};

/// Given to the program when it takes the place of one still running.
pub const REPLACE: &str = "--replace";
/// How long `open` may take to say that it failed. The new program waits
/// longer than this for the old one to end.
const OPENING: Duration = Duration::from_secs(3);

/// What other threads have to say.
enum Said {
    Event(Event),
    /// The new program was started, or why not.
    Started(Result<(), String>),
}

static SAID: Mutex<Vec<Said>> = Mutex::new(Vec::new());

thread_local! {
    static WATCH: OnceCell<Watch> = const { OnceCell::new() };
    static UPDATE: RefCell<Update<Release>> = const { RefCell::new(Update::None) };
    static RESTARTING: Cell<bool> = const { Cell::new(false) };
    /// The settings window put a new version in place while this one did too.
    static REPLACED: Cell<bool> = const { Cell::new(false) };
}

pub fn start() {
    WATCH.with(|watch| {
        watch.get_or_init(|| Watch::start(settings::Defaults, |event| say(Said::Event(event))));
    });
}

pub fn settings_changed() {
    WATCH.with(|watch| watch.get().iter().for_each(|watch| watch.settings_changed()));
}

/// The update to offer now.
pub fn update() -> Update<Release> {
    UPDATE.with_borrow(Clone::clone)
}

/// Installs the version the menu offers.
pub fn install() {
    if let Some(release) = UPDATE.with_borrow_mut(Update::begin) {
        WATCH.with(|watch| watch.get().iter().for_each(|watch| watch.install(release.clone())));
    }
}

fn say(said: Said) {
    SAID.lock().unwrap_or_else(PoisonError::into_inner).push(said);
    app::wake();
}

/// Takes in what other threads said, on the main one.
pub fn hear(mtm: MainThreadMarker) {
    let said = std::mem::take(&mut *SAID.lock().unwrap_or_else(PoisonError::into_inner));
    for said in said {
        match said {
            Said::Event(Event::Found { release, .. }) => {
                UPDATE.with_borrow_mut(|update| update.found(release));
            }
            Said::Event(Event::Installed(_)) => {
                // It is of the old version.
                settings::close_window();
                start_anew();
            }
            Said::Event(Event::Failed(_)) if REPLACED.take() => {
                UPDATE.with_borrow_mut(Update::failed);
                start_anew();
            }
            Said::Event(Event::Failed(e)) => failed(mtm, &e.to_string()),
            Said::Started(Ok(())) => NSApplication::sharedApplication(mtm).terminate(None),
            Said::Started(Err(e)) => {
                RESTARTING.set(false);
                failed(mtm, &e);
            }
        }
    }
}

fn failed(mtm: MainThreadMarker, why: &str) {
    UPDATE.with_borrow_mut(Update::failed);
    let t = settings::text(&settings::load());
    if app::show(mtm, &t.pair(t.update_failed, why), Some(t.open_downloads)) {
        menu::open_page(RELEASES_PAGE);
    }
}

/// The settings window put a new version in place: starts it, once this
/// program is done with putting one there itself.
pub fn restart() {
    if matches!(update(), Update::Installing(_)) {
        REPLACED.set(true);
    } else {
        start_anew();
    }
}

/// Starts the program anew from its bundle and ends this one.
fn start_anew() {
    if RESTARTING.replace(true) {
        return;
    }
    let bundle = NSBundle::mainBundle().bundlePath().to_string();
    std::thread::spawn(move || say(Said::Started(open(&bundle))));
}

/// `open` may wait for the new program, which waits for this one to end: it
/// counts as started when no failure is told in time.
fn open(bundle: &str) -> Result<(), String> {
    let mut open = Command::new("/usr/bin/open")
        .args(["-n", bundle, "--args", REPLACE])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("open: {e}"))?;
    let mut ended = None;
    logic::within(OPENING, Duration::from_millis(50), || {
        ended = open.try_wait().ok().flatten();
        ended.is_some()
    });
    match ended {
        Some(status) if !status.success() => Err(format!("open: {status}")),
        _ => Ok(()),
    }
}
