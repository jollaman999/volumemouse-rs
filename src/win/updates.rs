//! New versions as the tray icon tells of them. Looking for one and
//! installing it is up to [`Watch`]'s own thread, never the window's.

use std::sync::{Mutex, PoisonError};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use super::settings::Stored;
use super::tray::{self, Tray};
use crate::text::Text;
use crate::update::{Event, RELEASES_PAGE, Release, Watch};

/// Posted when there is something for [`Updates::heard`].
pub const WM_UPDATE: u32 = WM_APP + 7;

enum News {
    Watch(Event),
    /// The settings window put a new version in this program's place.
    Replaced,
}

/// Kept until the window takes them: a message alone can come while the
/// program is busy and be lost.
static NEWS: Mutex<Vec<News>> = Mutex::new(Vec::new());

fn add(news: News) {
    NEWS.lock().unwrap_or_else(PoisonError::into_inner).push(news);
}

/// What a click on the notification shown last does.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Notice {
    Install,
    OpenDownloads,
}

/// What is known of a new version `R`.
struct State<R> {
    found: Option<R>,
    installing: bool,
    failed: bool,
    /// The settings window installed one while this did too.
    replaced: bool,
    notice: Option<Notice>,
    /// The version found is still to be told of.
    untold: bool,
}

impl<R: Clone> State<R> {
    const NEW: Self = Self { found: None, installing: false, failed: false, replaced: false, notice: None, untold: false };

    /// Returns whether to show a notification.
    fn found(&mut self, release: R, tell: bool) -> bool {
        self.found = Some(release);
        if self.installing {
            self.untold |= tell;
            return false;
        }
        self.failed = false;
        if tell {
            self.notice = Some(Notice::Install);
        }
        tell
    }

    /// Returns what to install, None while that is being done.
    fn install(&mut self) -> Option<R> {
        let release = self.found.clone().filter(|_| !self.installing)?;
        self.installing = true;
        self.failed = false;
        self.notice = None;
        Some(release)
    }

    /// Returns whether the user is to be told: not when there is a new
    /// version to start all the same.
    fn failed(&mut self) -> bool {
        self.installing = false;
        if self.replaced {
            return false;
        }
        self.failed = true;
        self.notice = Some(Notice::OpenDownloads);
        true
    }

    /// Returns whether to start the new version now: not while the thread
    /// puts one in place too.
    fn replaced(&mut self) -> bool {
        self.replaced = true;
        !self.installing
    }
}

pub struct Updates {
    watch: Watch,
    state: State<Release>,
}

impl Updates {
    /// `hwnd` gets [`WM_UPDATE`].
    pub fn new(hwnd: HWND) -> Self {
        let raw = hwnd.0 as isize;
        let say = move |event| {
            add(News::Watch(event));
            let hwnd = HWND(raw as *mut _);
            let _ = unsafe { PostMessageW(Some(hwnd), WM_UPDATE, WPARAM(0), LPARAM(0)) };
        };
        Self { watch: Watch::start(Stored, say), state: State::NEW }
    }

    pub fn settings_changed(&self) {
        self.watch.settings_changed();
    }

    /// Takes the news there are. Returns whether a new version is in place
    /// and is to be started.
    pub fn heard(&mut self, tray: &Tray, text: &Text) -> bool {
        let news = std::mem::take(&mut *NEWS.lock().unwrap_or_else(PoisonError::into_inner));
        let mut restart = false;
        for news in news {
            match news {
                News::Watch(Event::Found { release, tell }) => {
                    let title = format!("{} ({})", text.update_found, release.version);
                    if self.state.found(release, tell) {
                        tray.notify(&title, text.update_ready, false);
                    }
                }
                News::Watch(Event::Installed(_)) => {
                    self.state.installing = false;
                    restart = true;
                }
                News::Watch(Event::Failed(e)) => restart |= !self.failed(tray, text, &e.to_string()),
                News::Replaced => restart |= self.state.replaced(),
            }
        }
        restart
    }

    /// Tells why there is no new version, and where to get it by hand.
    /// Returns false when there is one after all.
    fn failed(&mut self, tray: &Tray, text: &Text, why: &str) -> bool {
        let tell = self.state.failed();
        if tell {
            let mut body = format!("{why}\n");
            let untold = std::mem::take(&mut self.state.untold);
            if let Some(release) = self.state.found.as_ref().filter(|_| untold) {
                body += &format!("{} ({})\n", text.update_found, release.version);
            }
            tray.notify(text.update_failed, &(body + text.open_downloads), true);
        }
        tell
    }

    /// The new version is in place but did not start.
    pub fn not_started(&mut self, tray: &Tray, text: &Text, why: &str) {
        self.state.replaced = false;
        self.failed(tray, text, why);
    }

    /// The notification was clicked. Returns whether it installs now.
    pub fn clicked(&mut self) -> bool {
        match self.state.notice.take() {
            Some(Notice::Install) => self.install(),
            Some(Notice::OpenDownloads) => {
                tray::open_page(RELEASES_PAGE);
                false
            }
            None => false,
        }
    }

    /// Has the version found installed. Returns false if there is none or
    /// that is being done.
    pub fn install(&mut self) -> bool {
        let release = self.state.install();
        let installs = release.is_some();
        if let Some(release) = release {
            self.watch.install(release);
        }
        installs
    }

    pub fn menu(&self) -> tray::Update {
        tray::Update {
            version: self.state.found.as_ref().map(|r| r.version.clone()),
            installing: self.state.installing,
            failed: self.state.failed,
        }
    }
}

/// The settings window told that it put a new version in place.
pub fn replaced() {
    add(News::Replaced);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installs_once_and_offers_the_page_after_a_failure() {
        let mut s = State::NEW;
        assert_eq!(s.install(), None);
        assert!(s.found("2", true));
        assert_eq!(s.notice, Some(Notice::Install));
        assert_eq!(s.install(), Some("2"));
        assert_eq!(s.install(), None);
        assert!(!s.found("3", true));
        assert!(s.failed());
        assert_eq!((s.failed, s.notice), (true, Some(Notice::OpenDownloads)));
        assert!(s.untold);
        assert_eq!(s.install(), Some("3"));
        assert!(!s.failed);
    }

    #[test]
    fn a_version_told_before_shows_no_notification() {
        let mut s = State::NEW;
        assert!(!s.found("2", false));
        assert_eq!((s.found, s.notice), (Some("2"), None));
    }

    #[test]
    fn the_settings_windows_version_starts_once_this_is_done() {
        let mut s = State::NEW;
        assert!(s.replaced());
        s = State::NEW;
        s.found("2", false);
        s.install();
        assert!(!s.replaced());
        assert!(!s.failed());
        assert_eq!((s.installing, s.notice), (false, None));
    }
}
