//! Settings kept in volumemouse-rs/settings of the user's configuration
//! folder, and the start at login as a file for the desktop's autostart.
//! Also what the settings window needs from Linux, and how it talks with
//! the running program: through a socket, a line each way.

use std::cell::{Cell, OnceCell, RefCell};
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use eframe::egui;
use x11rb::protocol::xproto::{AtomEnum, ClientMessageEvent, ConnectionExt as _, EventMask};

use super::logic::HotkeyState;
use super::x11::X11;
use super::{Event, fonts, hotkeys, keys, logic};
use crate::config::{Settings, Value};
use crate::hotkey::{Hotkey, Modifiers};
use crate::lang::Lang;
use crate::ui::keys::Slot;
use crate::ui::{self, FontFile, Host};
use crate::update;

const NAME: &str = "volumemouse-rs";

thread_local! {
    /// For the thread that looks for changes. None in a Wayland session.
    static SCREEN: Option<X11> = if is_wayland() { None } else { X11::connect().ok() };
}

/// How long the settings window waits for the running program.
const ANSWER: Duration = Duration::from_secs(1);

/// The user's folder for configuration.
pub fn config_dir() -> Option<PathBuf> {
    folder("XDG_CONFIG_HOME").or_else(|| Some(folder("HOME")?.join(".config")))
}

/// An absolute path from the environment.
fn folder(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute())
}

fn own_dir() -> Option<PathBuf> {
    let dir = config_dir()?.join(NAME);
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

pub fn load() -> Settings {
    let file = own_dir().and_then(|dir| read(&dir.join("settings")).ok());
    parse(&file.unwrap_or_default())
}

/// The text of a file, empty for one that is not there. What is not UTF-8
/// spoils only the lines it is in.
fn read(path: &Path) -> std::io::Result<String> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(e),
    }
}

fn parse(file: &str) -> Settings {
    let get = |name: &str| logic::entries(file).find(|(n, _)| *n == name).map(|(_, v)| v);
    Settings::read(|name| get(name)?.parse().ok(), |name| get(name).map(str::to_string))
}

/// A failure is dropped: the setting then lasts until the stored ones are
/// next read.
pub fn save(settings: &Settings) {
    if let Some(dir) = own_dir() {
        let _ = change(&dir.join("settings"), |_| print(settings));
    }
}

/// Has a file hold what `new` makes of its text. One that cannot be read
/// stays as it is: what is in it was not taken into account.
fn change(path: &Path, new: impl FnOnce(&str) -> String) -> std::io::Result<()> {
    replace(path, &new(&read(path)?))
}

fn print(settings: &Settings) -> String {
    let line = |(name, value)| match value {
        Value::Number(v) => format!("{name}={v}\n"),
        Value::Text(t) => format!("{name}={t}\n"),
    };
    settings.values().into_iter().map(line).collect()
}

/// What the look for updates keeps, in a file next to the settings': the
/// settings window writes those at any time.
pub struct Updates;

impl Updates {
    fn get(name: &str) -> Option<String> {
        let file = read(&own_dir()?.join("updates")).ok()?;
        logic::entries(&file).find(|(n, _)| *n == name).map(|(_, v)| v.to_string())
    }

    fn set(name: &str, value: &str) {
        if let Some(path) = own_dir().map(|dir| dir.join("updates")) {
            let _ = change(&path, |file| logic::with_entry(file, name, value));
        }
    }
}

impl update::Store for Updates {
    fn settings(&self) -> Settings {
        load()
    }

    fn looked(&self) -> Option<u64> {
        Self::get("UpdateLooked")?.parse().ok()
    }

    fn set_looked(&self, unix_seconds: u64) {
        Self::set("UpdateLooked", &unix_seconds.to_string());
    }

    fn told(&self) -> Option<String> {
        Self::get("UpdateTold")
    }

    fn set_told(&self, version: &str) {
        Self::set("UpdateTold", version);
    }
}

/// Puts a whole new file in place, so that nobody reads half of one. Where
/// the path is a link, its target is replaced.
fn replace(path: &Path, text: &str) -> std::io::Result<()> {
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let new = path.with_extension(format!("{}.new", std::process::id()));
    let write = || {
        let mut file = File::create(&new)?;
        file.write_all(text.as_bytes())?;
        // On the disk first, or a crash could leave an empty file in place.
        file.sync_all()?;
        std::fs::rename(&new, &path)
    };
    write().inspect_err(|_| {
        let _ = std::fs::remove_file(&new);
    })
}

fn autostart_file() -> Option<PathBuf> {
    Some(config_dir()?.join("autostart/volumemouse-rs.desktop"))
}

/// Where the program is, as found out by the first call, which has to come
/// at the start: once an update put a new file there, the system tells of
/// the old one, which is gone.
pub fn exe() -> Option<&'static Path> {
    update::locate().ok()
}

/// Whether the desktop starts this very program at login.
pub fn starts_at_sign_in() -> bool {
    let file = autostart_file().and_then(|path| std::fs::read_to_string(path).ok());
    file.zip(exe().and_then(Path::to_str)).is_some_and(|(file, exe)| logic::autostarts(&file, exe))
}

pub fn set_start_at_sign_in(on: bool) {
    let Some(path) = autostart_file() else {
        return;
    };
    if !on {
        let _ = std::fs::remove_file(path);
    } else if let (Some(exe), Some(dir)) = (exe().and_then(Path::to_str), path.parent()) {
        let _ = std::fs::create_dir_all(dir);
        let _ = replace(&path, &logic::autostart(exe));
    }
}

/// Where locks and the socket are: a folder that ends with the session, or
/// the settings' own.
fn runtime_dir() -> Option<PathBuf> {
    folder("XDG_RUNTIME_DIR").filter(|dir| dir.is_dir()).or_else(own_dir)
}

/// Held by the first copy of what `name` says until its process ends, None
/// for a later one. Without a folder for it every copy is a first one.
pub fn first(name: &str) -> Option<Option<File>> {
    let path = runtime_dir().map(|dir| dir.join(format!("{NAME}{name}.lock")));
    let Some(file) = path.and_then(|path| File::create(path).ok()) else {
        return Some(None);
    };
    match file.try_lock() {
        Err(std::fs::TryLockError::WouldBlock) => None,
        _ => Some(Some(file)),
    }
}

/// As [`first`], for a copy that takes the place of one about to end: waits
/// that long for it.
pub fn first_within(name: &str, patience: Duration) -> Option<Option<File>> {
    let until = Instant::now() + patience;
    loop {
        let lock = first(name);
        if lock.is_some() || Instant::now() >= until {
            return lock;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// What the settings window asks of the running program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    /// The stored settings changed: use them.
    Reload,
    /// A field waits for a hotkey, or no longer does.
    Lend(bool),
    /// How the hotkeys are, answered with [`HotkeyState::print`].
    Hotkeys,
    /// A new version is in place: go on as that one.
    Restart,
}

impl Request {
    const ALL: [(Self, &str); 5] = [
        (Self::Reload, "reload"),
        (Self::Lend(true), "lend"),
        (Self::Lend(false), "return"),
        (Self::Hotkeys, "hotkeys"),
        (Self::Restart, "restart"),
    ];

    fn word(self) -> &'static str {
        Self::ALL.iter().find(|(r, _)| *r == self).map_or("", |(_, word)| word)
    }

    fn parse(word: &str) -> Option<Self> {
        Self::ALL.iter().find(|(_, w)| *w == word.trim()).map(|(r, _)| *r)
    }
}

fn socket() -> Option<PathBuf> {
    Some(runtime_dir()?.join(format!("{NAME}.sock")))
}

/// Has the main thread answer the settings window. Only for the first copy
/// of the program: the socket of one that ended is removed.
pub fn listen(events: Sender<Event>) {
    let Some(path) = socket() else {
        return;
    };
    let _ = std::fs::remove_file(&path);
    let Ok(listener) = UnixListener::bind(path) else {
        return;
    };
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let _ = answer(stream, &events);
        }
    });
}

fn answer(mut stream: UnixStream, events: &Sender<Event>) -> std::io::Result<()> {
    stream.set_read_timeout(Some(ANSWER))?;
    let mut line = String::new();
    BufReader::new(&stream).read_line(&mut line)?;
    if let Some(request) = Request::parse(&line) {
        let (tx, rx) = channel();
        let _ = events.send(Event::Asked(request, tx));
        writeln!(stream, "{}", rx.recv().unwrap_or_default())?;
    }
    Ok(())
}

/// Asks the running program and waits for its answer, None without one.
fn ask(request: Request) -> Option<String> {
    let mut stream = UnixStream::connect(socket()?).ok()?;
    stream.set_read_timeout(Some(ANSWER)).ok()?;
    writeln!(stream, "{}", request.word()).ok()?;
    let mut line = String::new();
    BufReader::new(&stream).read_line(&mut line).ok()?;
    Some(line.trim_end_matches('\n').to_string())
}

/// The programs started here that may still run.
static STARTED: Mutex<Vec<i32>> = Mutex::new(Vec::new());

fn started() -> MutexGuard<'static, Vec<i32>> {
    STARTED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs a program without waiting for it.
pub fn start(mut command: Command) {
    if let Ok(child) = command.spawn() {
        take_over([child.id() as i32]);
    }
}

/// Takes in the end of these children, or they would stay in the list of
/// processes. They may be those of the version before, which std cannot
/// wait for.
pub fn take_over(children: impl IntoIterator<Item = i32>) {
    unsafe extern "C" {
        fn waitpid(pid: i32, status: *mut i32, options: i32) -> i32;
    }
    for child in children {
        started().push(child);
        std::thread::spawn(move || {
            // Fails at once for what is no child.
            unsafe { waitpid(child, std::ptr::null_mut(), 0) };
            started().retain(|c| *c != child);
        });
    }
}

/// Goes on as the program in the file now, and returns only when that
/// fails. It stays the same process: ended, it could take with it a new one
/// it started, where the desktop runs each program as a service. All it has
/// open, the lock too, closes at that moment.
pub fn restart() -> std::io::Error {
    match exe() {
        Some(exe) => {
            let children = started().iter().map(ToString::to_string).collect::<Vec<_>>();
            Command::new(exe).arg(logic::REPLACE).args(children).exec()
        }
        None => std::io::ErrorKind::NotFound.into(),
    }
}

pub fn open_page(url: &str) {
    let mut command = Command::new("xdg-open");
    command.arg(url);
    start(command);
}

/// Starts the settings window in a process of its own.
pub fn start_window() {
    if let Some(exe) = exe() {
        let mut command = Command::new(exe);
        command.arg("--settings");
        start(command);
    }
}

pub fn is_wayland() -> bool {
    let var = |name| std::env::var(name).ok();
    logic::is_wayland(var("XDG_SESSION_TYPE").as_deref(), var("WAYLAND_DISPLAY").as_deref())
}

/// Shows the settings window until it is closed, or brings the one already
/// open to the front.
pub fn window() {
    exe();
    let x = if is_wayland() { None } else { X11::connect().ok() };
    let host = Linux { x, ..Linux::default() };
    let Some(lock) = first("-settings") else {
        if let Some(x) = &host.x {
            raise(x, &ui::title(&host));
        }
        return;
    };
    host.lock.replace(lock);
    let failed = match ui::run(&host) {
        Ok(false) => return,
        // The same process, as in [`restart`].
        Ok(true) => match exe() {
            Some(exe) => Command::new(exe).args(["--settings", ui::UPDATED]).exec().to_string(),
            None => return,
        },
        Err(e) => e,
    };
    eprintln!("volumemouse-rs: {failed}");
    std::process::exit(1);
}

/// Asks the window manager to bring the window of that title to the front.
fn raise(x: &X11, title: &str) {
    let windows = x.values(x.root, x.atoms._NET_CLIENT_LIST, AtomEnum::WINDOW.into());
    let titled = |&w: &u32| x.text(w, x.atoms._NET_WM_NAME, x.atoms.UTF8_STRING) == title;
    if let Some(window) = windows.into_iter().find(titled) {
        // From a program that acts for the user.
        let event = ClientMessageEvent::new(32, window, x.atoms._NET_ACTIVE_WINDOW, [2, 0, 0, 0, 0]);
        let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        if let Ok(sent) = x.conn.send_event(false, x.root, mask, event) {
            let _ = sent.check();
        }
    }
}

/// The keys down as the settings window was told of them, for a desktop
/// where the keyboard cannot be asked.
#[derive(Default)]
struct Told {
    /// Those let go stay until the window looked at them once.
    down: RefCell<Vec<(u16, bool)>>,
}

impl Told {
    fn take(&self, events: &[egui::Event]) {
        let mut down = self.down.borrow_mut();
        down.retain(|(_, let_go)| !let_go);
        for event in events {
            let (vk, pressed) = match event {
                egui::Event::Key { key, physical_key, pressed, .. } => {
                    (keys::from_egui(*key, *physical_key), *pressed)
                }
                // Ctrl with these comes as what it is for, and its end not.
                egui::Event::Copy => (Some(u16::from(b'C')), true),
                egui::Event::Cut => (Some(u16::from(b'X')), true),
                egui::Event::Paste(_) => (Some(u16::from(b'V')), true),
                egui::Event::WindowFocused(false) => {
                    down.clear();
                    continue;
                }
                _ => continue,
            };
            let Some(vk) = vk else {
                continue;
            };
            let once = !matches!(event, egui::Event::Key { .. });
            match down.iter_mut().find(|(v, _)| *v == vk) {
                Some(key) => key.1 = !pressed || once,
                None if pressed => down.push((vk, once)),
                None => {}
            }
        }
    }

    fn is_down(&self, vk: u16) -> bool {
        self.down.borrow().iter().any(|(v, _)| *v == vk)
    }
}

/// How long the X server's answer about the keys is used: the window asks
/// for each key there is at every frame.
const KEYS_FOR: Duration = Duration::from_millis(5);

#[derive(Default)]
struct Linux {
    /// Held while the window is open.
    lock: RefCell<Option<File>>,
    /// None in a Wayland session.
    x: Option<X11>,
    keys: Cell<Option<(Instant, [u8; 32])>>,
    codes: OnceCell<Vec<Vec<u8>>>,
    told: Told,
    /// The hotkeys as last asked for.
    hotkeys: RefCell<HotkeyState>,
}

impl Host for Linux {
    fn state(&self) -> Option<fn() -> String> {
        Some(|| {
            let rooms = SCREEN.with(|x| x.as_ref().map(X11::work_areas));
            format!("{:?}", (load(), starts_at_sign_in(), ask(Request::Hotkeys), rooms))
        })
    }

    fn room(&self, _: egui::Rect, middle: egui::Pos2) -> Option<egui::Rect> {
        let x = self.x.as_ref()?;
        let r = x.work_area(x.monitor((middle.x as i32, middle.y as i32)));
        let corner = |x: i32, y: i32| egui::pos2(x as f32, y as f32);
        Some(egui::Rect::from_min_max(corner(r.left, r.top), corner(r.right, r.bottom)))
    }

    fn system_language(&self) -> Lang {
        super::system_language()
    }

    fn fonts(&self, lang: Lang) -> Vec<FontFile> {
        fonts::of(lang)
    }

    fn load(&self) -> Settings {
        load()
    }

    fn save(&self, settings: &Settings) {
        save(settings);
        ask(Request::Reload);
    }

    fn starts_at_sign_in(&self) -> bool {
        starts_at_sign_in()
    }

    fn set_start_at_sign_in(&self, on: bool) {
        set_start_at_sign_in(on);
        ask(Request::Reload);
    }

    fn told(&self, events: &[egui::Event]) {
        self.told.take(events);
    }

    fn key_down(&self, vk: u16) -> bool {
        let Some(x) = &self.x else {
            return self.told.is_down(vk);
        };
        let keys = match self.keys.get() {
            Some((at, keys)) if at.elapsed() < KEYS_FOR => keys,
            _ => {
                let keys = x.keys_down().unwrap_or_default();
                self.keys.set(Some((Instant::now(), keys)));
                keys
            }
        };
        let codes = self.codes.get_or_init(|| (0..=0xfe).map(|vk| x.keycodes(vk)).collect());
        let codes = codes.get(usize::from(vk)).into_iter().flatten();
        codes.into_iter().any(|&code| hotkeys::is_down(&keys, code))
    }

    fn hotkey_taken(&self, hotkey: Hotkey) -> bool {
        self.x.as_ref().is_some_and(|x| hotkeys::is_taken(x, hotkey))
    }

    fn wheel_taken(&self, keys: Modifiers) -> bool {
        self.x.as_ref().is_some_and(|x| hotkeys::wheel_is_taken(x, keys))
    }

    /// As told with the hotkeys last asked for.
    fn wheel_missing(&self) -> bool {
        self.hotkeys.borrow().wheel_taken
    }

    /// Wayland has nothing a program could get the wheel over the windows of
    /// others with, and the portal's hotkeys are of keys alone.
    fn wheel_works(&self) -> bool {
        self.x.is_some()
    }

    fn hotkeys_missing(&self) -> [bool; Slot::ALL.len()] {
        let state = ask(Request::Hotkeys).and_then(|answer| HotkeyState::parse(&answer));
        self.hotkeys.replace(state.unwrap_or_default());
        self.hotkeys.borrow().taken
    }

    fn hotkeys_work(&self) -> bool {
        self.hotkeys.borrow().works
    }

    fn hotkeys_there(&self) -> [Option<String>; Slot::ALL.len()] {
        self.hotkeys.borrow().there.clone()
    }

    fn restart_running(&self) {
        ask(Request::Restart);
    }

    fn open_page(&self, url: &str) {
        open_page(url);
    }

    fn closed(&self) {
        self.lock.take();
    }

    fn lend_hotkeys(&self, on: bool) {
        ask(Request::Lend(on));
        if let Some(x) = &self.x {
            let _ = x.keep_keys(on);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{OsdStyle, Theme};

    #[test]
    fn a_file_reads_back() {
        let s = Settings {
            step: 7,
            osd_style: OsdStyle::Vertical,
            osd_last: OsdStyle::Vertical,
            hot_up: Hotkey::parse("Ctrl+="),
            hot_mute: Hotkey::parse("Shift+Left"),
            hot_wheel: Modifiers::parse("Ctrl+Alt"),
            ..Settings::default()
        };
        assert_eq!(parse(&print(&s)), s);
        let back = Settings { osd_back: Some(0x00_00ff), theme: Theme::Dark, ..s };
        assert_eq!(parse(&print(&back)), back);
        assert_eq!(parse(""), Settings::default());
        assert_eq!(parse("Step=x\nHotUp=\n[more]\n"), Settings::default());
    }

    #[test]
    fn a_broken_file_loses_no_more_than_it_has_to() {
        let dir = std::env::temp_dir().join(format!("volumemouse-rs-read-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("folder")).unwrap();
        let path = dir.join("settings");
        assert_eq!(read(&path).unwrap(), "");
        std::fs::write(&path, b"Step=7\nHotUp=\xff\xfe\nHotMute=F9\n").unwrap();
        let s = parse(&read(&path).unwrap());
        assert_eq!(s, Settings { step: 7, hot_mute: Hotkey::parse("F9"), ..Settings::default() });
        change(&path, |file| format!("{}more", file.lines().next().unwrap())).unwrap();
        assert_eq!(read(&path).unwrap(), "Step=7more");
        // Not taken for one that is not there.
        assert!(read(&dir.join("folder")).is_err());
        assert!(change(&dir.join("folder"), |_| "x".into()).is_err());
        assert!(dir.join("folder").is_dir());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_failed_write_leaves_nothing() {
        let dir = std::env::temp_dir().join(format!("volumemouse-rs-test-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("folder/full")).unwrap();
        let names = || std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect::<Vec<_>>();
        // A folder with something in it cannot be replaced.
        assert!(replace(&dir.join("folder"), "x").is_err());
        assert_eq!(names(), ["folder"]);
        replace(&dir.join("settings"), "a").unwrap();
        replace(&dir.join("settings"), "b").unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("settings")).unwrap(), "b");
        assert_eq!(names().len(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn requests_read_back() {
        for (request, word) in Request::ALL {
            assert_eq!(request.word(), word);
            assert_eq!(Request::parse(&format!("{word}\n")), Some(request));
        }
        assert_eq!(Request::parse(""), None);
    }

    fn key(key: egui::Key, pressed: bool) -> egui::Event {
        let modifiers = egui::Modifiers::NONE;
        egui::Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers }
    }

    #[test]
    fn keys_told_of_are_down() {
        let told = Told::default();
        told.take(&[key(egui::Key::SuperLeft, true), key(egui::Key::K, true)]);
        assert!(told.is_down(0x5b) && told.is_down(0x4b));
        // Pressed and let go in one frame, still seen once.
        told.take(&[key(egui::Key::K, false), key(egui::Key::F9, true), key(egui::Key::F9, false)]);
        assert!(told.is_down(0x5b) && told.is_down(0x4b) && told.is_down(0x78));
        told.take(&[]);
        assert!(told.is_down(0x5b) && !told.is_down(0x4b) && !told.is_down(0x78));
        told.take(&[egui::Event::Copy]);
        assert!(told.is_down(0x43));
        told.take(&[egui::Event::WindowFocused(false)]);
        assert!(!told.is_down(0x5b) && !told.is_down(0x43));
    }
}
