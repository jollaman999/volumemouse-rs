//! The window's own look for a new version, and putting it in place. Either
//! is done by a thread, for the window to go on meanwhile.

use std::sync::mpsc::{Receiver, Sender, channel};

use eframe::egui;

use super::Host;
use crate::text::Text;
use crate::update::{self, Error, Mark, Release};

/// What the window knows of a new version.
#[derive(Clone, Debug, PartialEq)]
pub enum State {
    /// Nobody asked.
    Unknown,
    Checking,
    CheckFailed(Error),
    UpToDate,
    Found(Release),
    Installing,
    Installed,
    Failed(Release, Error),
}

/// What the user can have done.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Check,
    Install(Release),
    OpenPage,
}

impl State {
    /// The button's label and what it asks for, nothing while busy.
    pub fn button(&self, t: &Text) -> (String, Option<Ask>) {
        match self {
            Self::Found(release) | Self::Failed(release, _) => {
                (t.update_to(&release.version), Some(Ask::Install(release.clone())))
            }
            Self::Unknown | Self::CheckFailed(_) | Self::UpToDate => {
                (t.check_now.to_string(), Some(Ask::Check))
            }
            Self::Checking | Self::Installing | Self::Installed => (t.check_now.to_string(), None),
        }
    }

    /// What to say of it, and whether that is a failure.
    pub fn says(&self, t: &Text) -> (String, bool) {
        let text = match self {
            Self::Unknown => "",
            Self::Checking => t.checking,
            Self::UpToDate => t.up_to_date,
            Self::Found(_) => t.update_found,
            Self::Installing => t.updating,
            Self::Installed => t.updated,
            Self::CheckFailed(e) => return (t.pair(t.check_failed, e), true),
            Self::Failed(_, e) => return (t.pair(t.update_failed, e), true),
        };
        (text.to_string(), false)
    }
}

pub struct Updates {
    pub state: State,
    done: (Sender<State>, Receiver<State>),
    program: Mark,
    /// The window closes for the new version's to open.
    pub reopens: bool,
}

impl Default for Updates {
    fn default() -> Self {
        Self { state: State::Unknown, done: channel(), program: Mark::now(), reopens: false }
    }
}

impl Updates {
    /// Does what was asked for.
    pub fn take(&mut self, ask: Ask, host: &dyn Host, ctx: &egui::Context) {
        match ask {
            Ask::OpenPage => host.open_page(update::RELEASES_PAGE),
            Ask::Check => self.start(State::Checking, ctx, || match update::check() {
                Ok(Some(release)) => State::Found(release),
                Ok(None) => State::UpToDate,
                Err(e) => State::CheckFailed(e),
            }),
            Ask::Install(release) => {
                self.start(State::Installing, ctx, move || match update::install(&release) {
                    Ok(()) => State::Installed,
                    Err(e) => State::Failed(release, e),
                });
            }
        }
    }

    fn start(
        &mut self,
        state: State,
        ctx: &egui::Context,
        work: impl FnOnce() -> State + Send + 'static,
    ) {
        self.state = state;
        let (done, ctx) = (self.done.0.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = done.send(work());
            ctx.request_repaint();
        });
    }

    #[cfg(test)]
    pub fn tell(&self, state: State) {
        let _ = self.done.0.send(state);
    }

    /// Waits for a version that is being put in place, for the running
    /// program to start anew from it though the window is closed.
    pub fn finish(&mut self, host: &dyn Host) {
        if self.state == State::Installing
            && let Ok(state) = self.done.1.recv()
        {
            self.done_with(state, host);
        }
    }

    /// Takes in what is done. The running program then starts anew from the
    /// file put in place.
    pub fn hear(&mut self, host: &dyn Host) {
        while let Ok(state) = self.done.1.try_recv() {
            self.done_with(state, host);
        }
    }

    /// Whether the window is now one of an old version, whoever put the new
    /// one in place. What the window itself does is waited for.
    pub fn is_old(&self) -> bool {
        self.state == State::Installed || (self.state != State::Installing && self.program.is_old())
    }

    fn done_with(&mut self, state: State, host: &dyn Host) {
        if state == State::Installed {
            host.restart_running();
        }
        self.state = state;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::Lang;
    use crate::text;

    #[test]
    fn a_failure_leaves_the_way_to_try_again() {
        let t = text::of(Lang::En);
        let release = update::release("99.0.0");
        let failed = State::Failed(release.clone(), Error::Busy);
        let install = ("Update to 99.0.0".to_string(), Some(Ask::Install(release.clone())));
        assert_eq!(failed.button(t), install);
        assert_eq!(State::Found(release).button(t), install);
        assert_eq!(failed.says(t), ("Update failed: another update is in progress".into(), true));
        assert_eq!(State::CheckFailed(Error::Busy).button(t).1, Some(Ask::Check));
        for busy in [State::Checking, State::Installing, State::Installed] {
            assert_eq!(busy.button(t).1, None);
            assert!(!busy.says(t).1);
        }
    }
}
