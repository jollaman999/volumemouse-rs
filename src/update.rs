//! New versions from the project's releases on GitHub.
//!
//! The running program looks for one from time to time and the settings
//! window when it opens. None is downloaded until the user asks for it.
//! Then its SHA-256 is held to the release's SHA256SUMS, and it is put in
//! this program's place: over the file on Linux, on Windows with the
//! running file moved aside first, on macOS the whole app at once. Whatever goes
//! wrong, the program stays as it was.

use std::fmt;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, OnceLock};
#[cfg(windows)]
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use crate::config::Settings;

/// Where a new version can be downloaded by hand.
pub const RELEASES_PAGE: &str = "https://github.com/jollaman999/volumemouse-rs/releases/latest";
const LATEST: &str = "https://api.github.com/repos/jollaman999/volumemouse-rs/releases/latest";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const SUMS: &str = "SHA256SUMS";

/// The most a download may have, in bytes and in time.
#[derive(Clone, Copy)]
struct Limit {
    bytes: u64,
    time: Duration,
}

const TEXT_LIMIT: Limit = Limit { bytes: 1 << 20, time: Duration::from_secs(30) };
const FILE_LIMIT: Limit = Limit { bytes: 64 << 20, time: Duration::from_secs(300) };

/// A version newer than this one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    /// Such as "0.3.1".
    pub version: String,
    /// The name of the file for this system.
    name: &'static str,
    file_url: String,
    sums_url: String,
}

/// Why there is no new version. What the system said is kept as it said it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// No release has a file for this system.
    NoSystem,
    /// The latest release has no version of the form 1.2.3.
    NoVersion,
    /// The latest release lacks this file.
    NoFile(String),
    /// The server at the address answered with this status.
    Status(String, u16),
    /// The address, and what was said.
    Get(String, String),
    /// The file at the address is larger than any should be.
    TooLarge(String),
    /// This version was withdrawn.
    Gone(String),
    /// SHA256SUMS has no line for the file.
    NoSum(String),
    /// The file is not the one SHA256SUMS is about.
    WrongSum(String),
    /// Where this program is cannot be told.
    NoProgram(String),
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    NoApp,
    /// macOS runs a downloaded app that was not moved from a copy it cannot
    /// be replaced in.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    NotMoved,
    /// Another process is putting one in place.
    Busy,
    /// The program at the path cannot be replaced.
    Replace(PathBuf, String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSystem => f.write_str("there is no release for this system"),
            Self::NoVersion => f.write_str("the latest release has no version"),
            Self::NoFile(name) => write!(f, "the latest release has no {name}"),
            Self::Status(url, status) => write!(f, "{} answered {status}", host(url)),
            Self::Get(url, e) => write!(f, "cannot download from {}: {e}", host(url)),
            Self::TooLarge(url) => write!(f, "the file from {} is too large", host(url)),
            Self::Gone(version) => write!(f, "{version} is no longer offered"),
            Self::NoSum(name) => write!(f, "{SUMS} does not list {name}"),
            Self::WrongSum(name) => write!(f, "the SHA-256 of {name} is not the one in {SUMS}"),
            Self::NoProgram(e) => write!(f, "cannot tell where this program is: {e}"),
            Self::NoApp => f.write_str("this program does not run from volumemouse-rs.app"),
            Self::NotMoved => {
                f.write_str("move volumemouse-rs.app to Applications and open it there first")
            }
            Self::Busy => f.write_str("another update is in progress"),
            Self::Replace(path, e) => write!(f, "cannot replace {}: {e}", path.display()),
        }
    }
}

/// The server an address names, or all of what is none.
fn host(url: &str) -> &str {
    let server = url.strip_prefix("https://").and_then(|rest| rest.split('/').next());
    server.unwrap_or(url)
}

/// Looks for a newer version. Waits for the answer.
pub fn check() -> Result<Option<Release>, Error> {
    let name = file_name(std::env::consts::OS, std::env::consts::ARCH).ok_or(Error::NoSystem)?;
    match get(&latest(), TEXT_LIMIT) {
        // There is no release yet.
        Err(Error::Status(_, 404)) => Ok(None),
        json => newer_release(&String::from_utf8_lossy(&json?), name, VERSION),
    }
}

/// Downloads the release, or one that came after it, and puts it in this
/// program's place. Waits until that is done. What runs stays the old version
/// until it is started anew.
pub fn install(release: &Release) -> Result<(), Error> {
    put(release, &place()?, check, get)
}

/// Removes what an update left behind.
pub fn clean_old() {
    let Ok(place) = place() else {
        return;
    };
    clean(&place);
    #[cfg(windows)]
    std::thread::spawn(move || {
        // The old program may take a moment to end.
        for _ in 0..10 {
            if old_programs(&place).filter(|old| !is_removed(old)).count() == 0 {
                break;
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    });
}

fn clean(place: &Path) {
    if work_paths(place).is_some_and(|(folder, lock)| folder.exists() || lock.exists()) {
        drop(Work::begin(place));
    }
}

/// Finds out where this program is. The first call has to come before any
/// update: Linux later tells of the old file, which is gone.
pub fn locate() -> Result<&'static Path, Error> {
    static PROGRAM: OnceLock<Result<PathBuf, String>> = OnceLock::new();
    match PROGRAM.get_or_init(|| std::env::current_exe().map_err(|e| e.to_string())) {
        Ok(path) => Ok(path),
        Err(e) => Err(Error::NoProgram(e.clone())),
    }
}

/// The program's file as it was at some moment.
pub struct Mark(Option<(SystemTime, u64)>);

impl Mark {
    pub fn now() -> Self {
        Self::of(locate().ok())
    }

    fn of(file: Option<&Path>) -> Self {
        Self(file.and_then(changed_and_size))
    }

    /// Whether another file took its place. One that is gone may be about to
    /// come back.
    pub fn is_old(&self) -> bool {
        self.differs(&Self::now())
    }

    fn differs(&self, now: &Self) -> bool {
        self.0.is_some() && now.0.is_some() && self.0 != now.0
    }
}

#[cfg(not(windows))]
fn changed_and_size(file: &Path) -> Option<(SystemTime, u64)> {
    let found = fs::metadata(file).ok()?;
    Some((found.modified().ok()?, found.len()))
}

/// Without opening the file, unless it is a link: the window asks twice a
/// second, and virus scanners look at each file that is opened.
#[cfg(windows)]
fn changed_and_size(file: &Path) -> Option<(SystemTime, u64)> {
    use windows::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, GetFileAttributesExW, GetFileExInfoStandard,
        WIN32_FILE_ATTRIBUTE_DATA,
    };
    let path = windows::core::HSTRING::from(file);
    let mut found = WIN32_FILE_ATTRIBUTE_DATA::default();
    unsafe { GetFileAttributesExW(&path, GetFileExInfoStandard, (&raw mut found).cast()) }.ok()?;
    if found.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
        let found = fs::metadata(file).ok()?;
        return Some((found.modified().ok()?, found.len()));
    }
    let long = |high: u32, low: u32| u64::from(high) << 32 | u64::from(low);
    let changed = found.ftLastWriteTime;
    // In steps of 100 ns since 1601.
    let changed = long(changed.dwHighDateTime, changed.dwLowDateTime);
    let since = Duration::new(changed / 10_000_000, (changed % 10_000_000) as u32 * 100);
    let start = SystemTime::UNIX_EPOCH - Duration::from_secs(11_644_473_600);
    Some((start + since, long(found.nFileSizeHigh, found.nFileSizeLow)))
}

/// What an update replaces: the program, or on macOS its app.
fn place() -> Result<PathBuf, Error> {
    let program = locate()?;
    #[cfg(target_os = "macos")]
    let program = movable_app(program)?;
    Ok(program.to_path_buf())
}

/// The app the program runs from, if it can be replaced there.
#[cfg(any(target_os = "macos", test))]
fn movable_app(program: &Path) -> Result<&Path, Error> {
    if program.components().any(|part| part.as_os_str() == "AppTranslocation") {
        return Err(Error::NotMoved);
    }
    app_of(program).ok_or(Error::NoApp)
}

#[cfg(any(target_os = "macos", test))]
fn app_of(program: &Path) -> Option<&Path> {
    let folder = program.parent()?;
    let app = folder.parent()?.parent()?;
    let bundled = folder.ends_with("Contents/MacOS") && app.extension()? == "app";
    bundled.then_some(app)
}

/// What a release has for a system.
fn file_name(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("windows", "x86_64") => Some("volumemouse-rs.exe"),
        ("linux", "x86_64") => Some("volumemouse-rs-linux-x86_64"),
        ("macos", "x86_64" | "aarch64") => Some("volumemouse-rs-mac.zip"),
        _ => None,
    }
}

/// A build to try updates with takes the latest release from a file.
#[cfg(feature = "dev")]
fn latest() -> String {
    std::env::var("VOLUMEMOUSE_LATEST").unwrap_or_else(|_| LATEST.to_string())
}

#[cfg(not(feature = "dev"))]
fn latest() -> String {
    LATEST.to_string()
}

fn agent(time: Duration) -> ureq::Agent {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .root_certs(RootCerts::PlatformVerifier)
        .unversioned_rustls_crypto_provider(provider)
        .build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .user_agent(format!("volumemouse-rs/{VERSION}"))
        // Also where a server sends on to.
        .https_only(true)
        .timeout_global(Some(time))
        .build()
        .new_agent()
}

fn get(url: &str, limit: Limit) -> Result<Vec<u8>, Error> {
    #[cfg(feature = "dev")]
    if let Some(path) = url.strip_prefix("file://") {
        let path = if cfg!(windows) { path.trim_start_matches('/') } else { path };
        let file = fs::read(path).map_err(|e| Error::Get(url.into(), e.to_string()))?;
        return if file.len() as u64 > limit.bytes {
            Err(Error::TooLarge(url.into()))
        } else {
            Ok(file)
        };
    }
    let failed = |e| match e {
        ureq::Error::StatusCode(status) => Error::Status(url.into(), status),
        ureq::Error::BodyExceedsLimit(_) => Error::TooLarge(url.into()),
        e => Error::Get(url.into(), e.to_string()),
    };
    let accept = "application/vnd.github+json, application/octet-stream";
    let mut answer = agent(limit.time).get(url).header("Accept", accept).call().map_err(failed)?;
    answer.body_mut().with_config().limit(limit.bytes).read_to_vec().map_err(failed)
}

/// The release GitHub tells of in `json`, if it is newer than `version`.
fn newer_release(json: &str, name: &'static str, version: &str) -> Result<Option<Release>, Error> {
    let tag = strings(json, "tag_name").next().ok_or(Error::NoVersion)?;
    let found = tag.strip_prefix('v').unwrap_or(tag);
    if numbers(found).is_none() {
        return Err(Error::NoVersion);
    }
    if !is_newer(found, version) {
        return Ok(None);
    }
    let url = |file: &str| {
        strings(json, "browser_download_url")
            .find(|url| url.rsplit('/').next() == Some(file))
            .map(str::to_string)
            .ok_or_else(|| Error::NoFile(file.to_string()))
    };
    let (file_url, sums_url) = (url(name)?, url(SUMS)?);
    Ok(Some(Release { version: found.to_string(), name, file_url, sums_url }))
}

/// The strings `json` has under a key. A key within a string is none: its
/// quotes are escaped there. Not for strings with escapes of their own.
fn strings<'a>(json: &'a str, key: &str) -> impl Iterator<Item = &'a str> {
    let key = format!("\"{key}\"");
    let mut rest = json;
    std::iter::from_fn(move || {
        loop {
            rest = &rest[rest.find(&key)? + key.len()..];
            let value = rest.trim_start().strip_prefix(':').map(str::trim_start);
            if let Some(value) = value.and_then(|v| v.strip_prefix('"')) {
                return value.split('"').next();
            }
        }
    })
}

/// The numbers of a version such as "0.3.1".
fn numbers(version: &str) -> Option<[u64; 3]> {
    let mut parts = version.split('.');
    let mut next = || {
        let digits = parts.next().filter(|p| p.bytes().all(|b| b.is_ascii_digit()))?;
        digits.parse::<u64>().ok()
    };
    let numbers = [next()?, next()?, next()?];
    parts.next().is_none().then_some(numbers)
}

fn is_newer(version: &str, than: &str) -> bool {
    numbers(version).zip(numbers(than)).is_some_and(|(a, b)| a > b)
}

/// The SHA-256 that `sums` has for a file, in hexadecimal.
fn sum_of<'a>(sums: &'a str, name: &str) -> Option<&'a str> {
    sums.lines().find_map(|line| {
        let (sum, file) = line.split_once(char::is_whitespace)?;
        let file = file.trim();
        let whole = sum.len() == 64 && sum.bytes().all(|b| b.is_ascii_hexdigit());
        (whole && file.strip_prefix('*').unwrap_or(file) == name).then_some(sum)
    })
}

fn has_sum(file: &[u8], sum: &str) -> bool {
    let digest = ring::digest::digest(&ring::digest::SHA256, file);
    let hex: String = digest.as_ref().iter().map(|b| format!("{b:02x}")).collect();
    hex.eq_ignore_ascii_case(sum)
}

/// Puts what `check` finds at `place`, downloaded with `get`: by then there
/// may be a newer one than `release`, or another process put it there.
fn put(
    release: &Release,
    place: &Path,
    check: impl Fn() -> Result<Option<Release>, Error>,
    get: impl Fn(&str, Limit) -> Result<Vec<u8>, Error>,
) -> Result<(), Error> {
    // First, so nothing is downloaded that cannot be put in place.
    let work = Work::begin(place)?;
    let release = check()?.ok_or_else(|| Error::Gone(release.version.clone()))?;
    let sums = get(&release.sums_url, TEXT_LIMIT)?;
    let sums = String::from_utf8_lossy(&sums);
    let sum = sum_of(&sums, release.name).ok_or_else(|| Error::NoSum(release.name.into()))?;
    // Another process may have done it already.
    if fs::read(place).is_ok_and(|file| has_sum(&file, sum)) {
        return Ok(());
    }
    let file = get(&release.file_url, FILE_LIMIT)?;
    if !has_sum(&file, sum) {
        return Err(Error::WrongSum(release.name.into()));
    }
    replace(&work.folder, place, &file).map_err(|e| Error::Replace(place.into(), e.to_string()))
}

/// The folder an update is made ready in, on the same disk as the program,
/// and the file locked meanwhile.
fn work_paths(place: &Path) -> Option<(PathBuf, PathBuf)> {
    let parent = place.parent()?;
    Some((parent.join(".volumemouse-rs-update"), parent.join(".volumemouse-rs-update.lock")))
}

/// An update in the making, one at a time for all processes.
struct Work {
    folder: PathBuf,
    /// Let go of once the folder is gone.
    _lock: Lock,
}

impl Work {
    fn begin(place: &Path) -> Result<Self, Error> {
        let failed = |e: io::Error| Error::Replace(place.into(), e.to_string());
        let paths = work_paths(place).ok_or(Error::NoProgram(place.display().to_string()))?;
        let (folder, lock) = paths;
        let lock = Lock::take(lock).map_err(failed)?.ok_or(Error::Busy)?;
        // What an update that was cut short left.
        match fs::symlink_metadata(&folder) {
            Ok(found) if !is_own_folder(&found) => {
                return Err(failed(not_ours(&folder)));
            }
            Ok(_) => fs::remove_dir_all(&folder).map_err(failed)?,
            Err(_) => {}
        }
        // Fails if somebody put something there since.
        create_own_folder(&folder).map_err(failed)?;
        Ok(Self { folder, _lock: lock })
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

/// The program may be in a folder others can write to.
fn not_ours(path: &Path) -> io::Error {
    io::Error::other(format!("{} may be another user's", path.display()))
}

/// Whether it is a folder, not a link to one, that nobody else can change.
#[cfg(unix)]
fn is_own_folder(found: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    found.is_dir() && found.uid() == user() && found.mode() & 0o022 == 0
}

#[cfg(windows)]
fn is_own_folder(found: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
    found.is_dir() && found.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0
}

#[cfg(unix)]
fn create_own_folder(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new().mode(0o700).create(path)
}

#[cfg(windows)]
fn create_own_folder(path: &Path) -> io::Result<()> {
    fs::create_dir(path)
}

#[cfg(unix)]
fn user() -> u32 {
    unsafe extern "C" {
        safe fn geteuid() -> u32;
    }
    geteuid()
}

/// A file only one process has at a time. The system lets go of it if the
/// process ends.
struct Lock {
    #[cfg_attr(windows, allow(dead_code))]
    path: PathBuf,
    _file: File,
}

impl Lock {
    /// None if another process has it.
    fn take(path: PathBuf) -> io::Result<Option<Self>> {
        Ok(hold(&path)?.map(|file| Self { path, _file: file }))
    }
}

#[cfg(unix)]
impl Drop for Lock {
    /// Before it is let go of, so that it is never one of the next process.
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// Creates the file, or opens this user's own, and locks it.
#[cfg(unix)]
fn hold(path: &Path) -> io::Result<Option<File>> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    let is_gone = |e: &io::Error| e.kind() == io::ErrorKind::NotFound;
    // Again when the one before removes it meanwhile.
    for _ in 0..100 {
        let new = File::options().write(true).create_new(true).mode(0o600).open(path);
        let file = match new {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                match fs::symlink_metadata(path) {
                    Ok(found) if !found.is_file() || found.uid() != user() => {
                        return Err(not_ours(path));
                    }
                    Err(e) if !is_gone(&e) => return Err(e),
                    _ => {}
                }
                match File::options().write(true).open(path) {
                    Err(e) if is_gone(&e) => continue,
                    file => file?,
                }
            }
            new => new?,
        };
        if let Err(fs::TryLockError::WouldBlock) = file.try_lock() {
            return Ok(None);
        }
        let own = file.metadata()?;
        let same = |found: fs::Metadata| (found.dev(), found.ino()) == (own.dev(), own.ino());
        if fs::symlink_metadata(path).is_ok_and(same) {
            return Ok(Some(file));
        }
    }
    Ok(None)
}

/// Creates the file for as long as it is open, None if another process has
/// it.
#[cfg(windows)]
fn hold(path: &Path) -> io::Result<Option<File>> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows::Win32::Foundation::ERROR_SHARING_VIOLATION;
    use windows::Win32::Storage::FileSystem::{
        FILE_FLAG_DELETE_ON_CLOSE, FILE_FLAG_OPEN_REPARSE_POINT,
    };
    let flags = FILE_FLAG_DELETE_ON_CLOSE | FILE_FLAG_OPEN_REPARSE_POINT;
    let mut options = File::options();
    options.write(true).create(true).share_mode(0).custom_flags(flags.0);
    match options.open(path) {
        Err(e) if e.raw_os_error() == Some(ERROR_SHARING_VIOLATION.0 as i32) => Ok(None),
        file => file.map(Some),
    }
}

#[cfg(target_os = "linux")]
fn replace(folder: &Path, place: &Path, file: &[u8]) -> io::Result<()> {
    let new = folder.join("new");
    write(&new, file)?;
    fs::set_permissions(&new, fs::metadata(place)?.permissions())?;
    fs::rename(new, place)
}

#[cfg(windows)]
fn replace(folder: &Path, place: &Path, file: &[u8]) -> io::Result<()> {
    let new = folder.join("new.exe");
    write(&new, file)?;
    let old = old_programs(place).find(|old| is_removed(old));
    let old = old.ok_or_else(|| io::Error::other("programs of older versions still run"))?;
    let _swapping = SWAPPING.lock().unwrap_or_else(PoisonError::into_inner);
    swap(&new, place, &old)
}

/// Held while there may be no program in its place.
#[cfg(windows)]
static SWAPPING: Mutex<()> = Mutex::new(());

/// Waits for a program half put in place and has no other begin. To be
/// called last before this process ends.
#[cfg(windows)]
pub fn settle() {
    std::mem::forget(SWAPPING.lock());
}

/// Where the program may be moved to: Windows does not remove one that
/// runs. More than one, as a settings window may still be of the version
/// before.
#[cfg(any(windows, test))]
fn old_programs(place: &Path) -> impl Iterator<Item = PathBuf> {
    ["old.exe", "old2.exe", "old3.exe", "old4.exe"].into_iter().map(|end| place.with_extension(end))
}

/// Removes a file, if there is one. Whether it is gone.
#[cfg(any(windows, test))]
fn is_removed(file: &Path) -> bool {
    fs::remove_file(file).map_or_else(|e| e.kind() == io::ErrorKind::NotFound, |()| true)
}

#[cfg(target_os = "macos")]
fn replace(folder: &Path, place: &Path, file: &[u8]) -> io::Result<()> {
    let (zip, new) = (folder.join("new.zip"), folder.join("new"));
    write(&zip, file)?;
    let mut ditto = std::process::Command::new("/usr/bin/ditto");
    let status = ditto.args(["-x", "-k"]).args([&zip, &new]).status()?;
    if !status.success() {
        return Err(io::Error::other(format!("ditto: {status}")));
    }
    let app = new.join("volumemouse-rs.app");
    if !app.join("Contents/MacOS/volumemouse-rs").is_file() {
        return Err(io::Error::other("the download has no volumemouse-rs.app"));
    }
    exchange(&app, place)
}

/// Has two paths change places in one step, so that there is an app at
/// `place` whenever the computer stops.
#[cfg(target_os = "macos")]
fn exchange(new: &Path, place: &Path) -> io::Result<()> {
    use std::ffi::{CString, c_char, c_int, c_uint};
    use std::os::unix::ffi::OsStrExt;
    unsafe extern "C" {
        fn renamex_np(from: *const c_char, to: *const c_char, flags: c_uint) -> c_int;
    }
    const RENAME_SWAP: c_uint = 2;
    let new = CString::new(new.as_os_str().as_bytes())?;
    let place = CString::new(place.as_os_str().as_bytes())?;
    match unsafe { renamex_np(new.as_ptr(), place.as_ptr(), RENAME_SWAP) } {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = File::create_new(path)?;
    file.write_all(bytes)?;
    // On the disk before it takes the program's place.
    file.sync_all()
}

/// Moves what is at `place` to `old` and `new` to `place`, or leaves
/// `place` as it was.
#[cfg(any(windows, test))]
fn swap(new: &Path, place: &Path, old: &Path) -> io::Result<()> {
    fs::rename(place, old)?;
    fs::rename(new, place).inspect_err(|_| {
        let _ = fs::rename(old, place);
    })
}

/// What [`Watch`] tells of.
pub enum Event {
    /// There is a new version. `tell` the first time only.
    Found {
        release: Release,
        #[cfg_attr(target_os = "macos", allow(dead_code))]
        tell: bool,
    },
    /// It is in place, and to be started.
    Installed(#[allow(dead_code)] Release),
    Failed(Error),
}

/// What is kept from one start to the next.
pub trait Store {
    fn settings(&self) -> Settings;
    /// When a look for a new version last got an answer.
    fn looked(&self) -> Option<u64>;
    fn set_looked(&self, unix_seconds: u64);
    /// The version last told of.
    fn told(&self) -> Option<String>;
    fn set_told(&self, version: &str);
}

enum Asked {
    SettingsChanged,
    Install(Release),
}

/// The running program's one thread for updates. It sleeps until the next
/// look for a new version, or until asked to do something.
pub struct Watch(Sender<Asked>);

/// Looks begin this long after the start, for the network to be there when
/// the user has just signed in.
const QUIET: Duration = Duration::from_secs(30);
/// The longest sleep at once: its clock may stand still while the computer
/// sleeps.
const NAP: Duration = Duration::from_secs(15 * 60);
const HOUR: u64 = 3600;
/// How long after a look that failed the next one is, in seconds. Twice as
/// long after each further one, up to an hour.
const RETRY: u64 = 900;
/// A look this far in the future, in seconds, was just now by a clock set
/// back a little.
const SLACK: u64 = 300;

impl Watch {
    pub fn start(store: impl Store + Send + 'static, say: impl Fn(Event) + Send + 'static) -> Self {
        let (ask, asked) = channel();
        std::thread::spawn(move || watch(&asked, &store, &say, check, install, QUIET));
        Self(ask)
    }

    /// The stored settings may be others now.
    pub fn settings_changed(&self) {
        let _ = self.0.send(Asked::SettingsChanged);
    }

    /// Told of with [`Event::Installed`] or [`Event::Failed`].
    pub fn install(&self, release: Release) {
        let _ = self.0.send(Asked::Install(release));
    }
}

/// Runs until nobody is left to ask.
fn watch(
    asked: &Receiver<Asked>,
    store: &impl Store,
    say: &impl Fn(Event),
    check: impl Fn() -> Result<Option<Release>, Error>,
    install: impl Fn(&Release) -> Result<(), Error>,
    quiet: Duration,
) {
    let begin = Instant::now() + quiet;
    let mut last = store.looked();
    let mut starting = true;
    // The looks that failed since the last answer.
    let mut failed = 0;
    loop {
        let settings = store.settings();
        let mut due = Duration::MAX;
        let got = if settings.update_check {
            due = until_due(unix_now(), last, gap(settings.update_hours, starting, failed));
            let wait = due.max(begin.saturating_duration_since(Instant::now()));
            asked.recv_timeout(wait.min(NAP))
        } else {
            asked.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        match got {
            Ok(Asked::SettingsChanged) => {}
            Ok(Asked::Install(release)) => {
                let done = install(&release);
                // Asked again meanwhile: that was about the same one.
                while asked.try_recv().is_ok() {}
                say(match done {
                    Ok(()) => Event::Installed(release),
                    Err(e) => Event::Failed(e),
                });
            }
            Err(RecvTimeoutError::Timeout) if due.is_zero() => {
                let found = check();
                let now = unix_now();
                (last, starting) = (Some(now), false);
                if found.is_ok() {
                    failed = 0;
                    store.set_looked(now);
                } else {
                    failed = failed.saturating_add(1);
                }
                if let Ok(Some(release)) = found {
                    let tell = store.told().as_ref() != Some(&release.version);
                    if tell {
                        store.set_told(&release.version);
                    }
                    say(Event::Found { release, tell });
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_secs()
}

/// The seconds between two looks. After a start the next is due once the
/// last is an hour ago, and after `failed` ones in a row soon.
fn gap(hours: u32, starting: bool, failed: u32) -> u64 {
    match failed {
        0 if starting => HOUR,
        0 => u64::from(hours) * HOUR,
        n => RETRY << (n - 1).min(2),
    }
}

/// How long until the next look, `last` being the one before, both in Unix
/// seconds, and `gap` what is to be between them.
fn until_due(now: u64, last: Option<u64>, gap: u64) -> Duration {
    match last {
        Some(last) if last <= now + SLACK => Duration::from_secs((last + gap).saturating_sub(now)),
        _ => Duration::ZERO,
    }
}

#[cfg(test)]
pub fn release(version: &str) -> Release {
    Release {
        version: version.to_string(),
        name: "volumemouse-rs-linux-x86_64",
        file_url: "https://host/file".to_string(),
        sums_url: "https://host/sums".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

    use super::*;

    const LINUX: &str = "volumemouse-rs-linux-x86_64";

    #[test]
    fn each_system_has_its_file() {
        assert_eq!(file_name("windows", "x86_64"), Some("volumemouse-rs.exe"));
        assert_eq!(file_name("linux", "x86_64"), Some(LINUX));
        assert_eq!(file_name("macos", "x86_64"), Some("volumemouse-rs-mac.zip"));
        assert_eq!(file_name("macos", "aarch64"), Some("volumemouse-rs-mac.zip"));
        assert_eq!(file_name("linux", "aarch64"), None);
        assert_eq!(file_name("windows", "aarch64"), None);
    }

    #[test]
    fn versions_are_compared_as_numbers() {
        assert!(is_newer("0.10.0", "0.9.9"));
        assert!(is_newer("1.0.0", "0.99.99"));
        assert!(is_newer("0.3.1", "0.3.0"));
        assert!(!is_newer("0.3.0", "0.3.0"));
        assert!(!is_newer("0.2.9", "0.3.0"));
        for odd in ["", "1", "1.2", "1.2.3.4", "1.2.x", "1.2.3-rc1", "+1.2.3", "1..3", "v1.2.3"] {
            assert_eq!(numbers(odd), None, "{odd}");
            assert!(!is_newer(odd, "0.0.0"));
        }
    }

    fn json(tag: &str, files: &[&str]) -> String {
        let asset = |file: &&str| {
            format!(r#"{{"name": "{file}", "browser_download_url": "https://host/d/{file}"}}"#)
        };
        let assets: Vec<_> = files.iter().map(asset).collect();
        let body =
            r#"\"tag_name\": \"v99.0.0\", \"browser_download_url\": \"https://evil/SHA256SUMS\""#;
        format!(
            r#"{{"name": "tag_name", "body": "{body}", "tag_name" : "{tag}", "assets": [{}]}}"#,
            assets.join(", ")
        )
    }

    #[test]
    fn a_newer_release_is_found() {
        let files = ["volumemouse-rs-linux-x86_64.tar.gz", LINUX, "SHA256SUMS"];
        let found = newer_release(&json("v0.3.1", &files), LINUX, "0.3.0").unwrap().unwrap();
        assert_eq!(found.version, "0.3.1");
        assert_eq!(found.file_url, format!("https://host/d/{LINUX}"));
        assert_eq!(found.sums_url, "https://host/d/SHA256SUMS");
        for old in ["v0.3.0", "v0.2.9", "0.3.0"] {
            assert_eq!(newer_release(&json(old, &files), LINUX, "0.3.0"), Ok(None));
        }
    }

    #[test]
    fn a_release_that_lacks_something_is_refused() {
        let look = |json: &str| newer_release(json, LINUX, "0.3.0");
        let no_file = |name: &str| Err(Error::NoFile(name.to_string()));
        assert_eq!(look(&json("v0.3.1", &["SHA256SUMS"])), no_file(LINUX));
        assert_eq!(look(&json("v0.3.1", &[LINUX])), no_file("SHA256SUMS"));
        assert_eq!(look(&json("latest", &[LINUX, "SHA256SUMS"])), Err(Error::NoVersion));
        for broken in ["", "{}", "\"tag_name\"", "\"tag_name\": \"", "<html>"] {
            assert_eq!(look(broken), Err(Error::NoVersion), "{broken}");
        }
    }

    /// The SHA-256 of "new".
    const NEW_SUM: &str = "11507a0e2f5e69d5dfa40a62a1bd7b6ee57e6bcd85c67c9b8431b36fff21c437";

    #[test]
    fn sums_are_read_by_name() {
        let sums =
            format!("{}  {LINUX}.tar.gz\nab12  {LINUX}\n{NEW_SUM} *{LINUX}\n", "0".repeat(64));
        assert_eq!(sum_of(&sums, LINUX), Some(NEW_SUM));
        assert_eq!(sum_of(&sums, "volumemouse-rs.exe"), None);
        assert_eq!(sum_of("", LINUX), None);
        assert!(has_sum(b"new", NEW_SUM));
        assert!(has_sum(b"new", &NEW_SUM.to_uppercase()));
        assert!(!has_sum(b"New", NEW_SUM));
    }

    /// A folder with the program "old" in it.
    fn installed(test: &str) -> (PathBuf, PathBuf) {
        let folder =
            std::env::temp_dir().join(format!("volumemouse-rs-{test}-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let program = folder.join("volumemouse-rs");
        fs::write(&program, "old").unwrap();
        (folder, program)
    }

    fn names(folder: &Path) -> Vec<String> {
        let entries = fs::read_dir(folder).unwrap();
        let mut names: Vec<_> =
            entries.map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn only_a_file_with_the_right_sum_is_put_in_place() {
        use std::os::unix::fs::PermissionsExt;
        let (folder, program) = installed("put");
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let good = format!("{NEW_SUM}  {LINUX}\n");
        let asked = RefCell::new(Vec::new());
        let put = |found: Result<Option<&str>, Error>, sums: &str, file: Result<&str, Error>| {
            asked.borrow_mut().clear();
            let done = put(
                &release("98.0.0"),
                &program,
                || found.clone().map(|v| v.map(release)),
                |url, _| {
                    asked.borrow_mut().push(url.to_string());
                    let file = if url.ends_with("sums") { Ok(sums) } else { file.clone() };
                    file.map(|f| f.as_bytes().to_vec())
                },
            );
            (done, fs::read_to_string(&program).unwrap(), asked.borrow().len())
        };
        let kept = |e: Error, downloads| (Err(e), "old".to_string(), downloads);
        let offline = Error::Get("https://host/file".into(), "offline".into());

        assert_eq!(put(Ok(None), &good, Ok("new")), kept(Error::Gone("98.0.0".into()), 0));
        assert_eq!(put(Err(offline.clone()), &good, Ok("new")), kept(offline.clone(), 0));
        assert_eq!(put(Ok(Some("99.0.0")), "", Ok("new")), kept(Error::NoSum(LINUX.into()), 1));
        assert_eq!(
            put(Ok(Some("99.0.0")), &good, Ok("New")),
            kept(Error::WrongSum(LINUX.into()), 2)
        );
        assert_eq!(put(Ok(Some("99.0.0")), &good, Err(offline.clone())), kept(offline, 2));
        assert_eq!(put(Ok(Some("99.0.0")), &good, Ok("new")), (Ok(()), "new".to_string(), 2));
        assert_eq!(fs::metadata(&program).unwrap().permissions().mode() & 0o777, 0o755);
        // There already: not downloaded again.
        assert_eq!(put(Ok(Some("99.0.0")), &good, Ok("new")), (Ok(()), "new".to_string(), 1));
        assert_eq!(names(&folder), ["volumemouse-rs"]);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn one_update_at_a_time() {
        let (folder, program) = installed("work");
        let first = Work::begin(&program).unwrap();
        assert_eq!(Work::begin(&program).err(), Some(Error::Busy));
        assert!(first.folder.exists());
        drop(first);
        assert_eq!(names(&folder), ["volumemouse-rs"]);
        // One that was cut short holds nothing up.
        let (left, lock) = work_paths(&program).unwrap();
        // Not open to a group, whatever the umask is.
        create_own_folder(&left).unwrap();
        fs::write(left.join("new"), "half").unwrap();
        fs::write(lock, "").unwrap();
        let work = Work::begin(&program).unwrap();
        assert!(names(&work.folder).is_empty());
        drop(work);
        assert_eq!(names(&folder), ["volumemouse-rs"]);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn an_update_that_ends_leaves_the_next_one_alone() {
        let (folder, program) = installed("turns");
        let (inside, done) = (AtomicBool::new(false), AtomicU32::new(0));
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    for _ in 0..500 {
                        let work = match Work::begin(&program) {
                            Err(Error::Busy) => continue,
                            work => work.unwrap(),
                        };
                        assert!(!inside.swap(true, Relaxed));
                        fs::write(work.folder.join("new"), "new").unwrap();
                        std::thread::yield_now();
                        assert!(work.folder.join("new").exists());
                        inside.store(false, Relaxed);
                        drop(work);
                        done.fetch_add(1, Relaxed);
                    }
                });
            }
        });
        assert!(done.into_inner() > 1);
        assert_eq!(names(&folder), ["volumemouse-rs"]);
        fs::remove_dir_all(folder).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn what_another_user_may_have_put_there_is_left_alone() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let (parent, _) = installed("others");
        let good = format!("{NEW_SUM}  {LINUX}\n");
        let get = |url: &str, _: Limit| {
            Ok(if url.ends_with("sums") { good.clone().into_bytes() } else { b"new".to_vec() })
        };
        let cases: [(&str, fn(&Path, &Path, &Path)); 4] = [
            ("folder is a link", |folder, _, mine| symlink(mine, folder).unwrap()),
            ("folder is open to all", |folder, _, _| {
                fs::create_dir(folder).unwrap();
                fs::set_permissions(folder, fs::Permissions::from_mode(0o777)).unwrap();
                fs::write(folder.join("new"), "theirs").unwrap();
            }),
            ("lock is a link", |_, lock, mine| symlink(mine.join("file"), lock).unwrap()),
            ("lock is a link to nothing", |_, lock, mine| {
                symlink(mine.join("none"), lock).unwrap()
            }),
        ];
        for (case, prepare) in cases {
            let (bin, mine) = (parent.join(case), parent.join(format!("{case}, mine")));
            fs::create_dir(&bin).unwrap();
            fs::create_dir(&mine).unwrap();
            fs::write(mine.join("file"), "mine").unwrap();
            let program = bin.join("volumemouse-rs");
            fs::write(&program, "old").unwrap();
            let (folder, lock) = work_paths(&program).unwrap();
            prepare(&folder, &lock, &mine);
            let before = names(&bin);

            clean(&program);
            let done = put(&release("99.0.0"), &program, || Ok(Some(release("99.0.0"))), get);
            assert!(matches!(done, Err(Error::Replace(..))), "{case}: {done:?}");
            assert_eq!(fs::read_to_string(&program).unwrap(), "old", "{case}");
            assert_eq!(names(&bin), before, "{case}");
            assert_eq!(names(&mine), ["file"], "{case}");
            assert_eq!(fs::read_to_string(mine.join("file")).unwrap(), "mine", "{case}");
            if case.contains("open to all") {
                assert_eq!(fs::read_to_string(folder.join("new")).unwrap(), "theirs");
            }
        }
        fs::remove_dir_all(parent).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn the_folder_is_closed_to_others() {
        use std::os::unix::fs::PermissionsExt;
        let (folder, program) = installed("closed");
        let work = Work::begin(&program).unwrap();
        assert_eq!(fs::metadata(&work.folder).unwrap().permissions().mode() & 0o777, 0o700);
        drop(work);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_program_that_cannot_be_swapped_stays() {
        let (folder, program) = installed("swap");
        let (new, old) = (folder.join("new"), folder.join("volumemouse-rs.old.exe"));
        assert!(swap(&new, &program, &old).is_err());
        assert_eq!(fs::read_to_string(&program).unwrap(), "old");
        assert_eq!(names(&folder), ["volumemouse-rs"]);
        // Over what the update before left.
        fs::write(&old, "older").unwrap();
        fs::write(&new, "new").unwrap();
        swap(&new, &program, &old).unwrap();
        assert_eq!(fs::read_to_string(&program).unwrap(), "new");
        assert_eq!(fs::read_to_string(&old).unwrap(), "old");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_window_knows_that_its_program_was_replaced() {
        let (folder, program) = installed("mark");
        let mark = || Mark::of(Some(&program));
        let before = mark();
        assert!(!before.differs(&mark()));
        let old = folder.join("volumemouse-rs.old.exe");
        fs::rename(&program, &old).unwrap();
        // Between the two steps on Windows, and after a failed one.
        assert!(!before.differs(&mark()) && !mark().differs(&before));
        fs::rename(&old, &program).unwrap();
        assert!(!before.differs(&mark()));
        fs::write(folder.join("new"), "another").unwrap();
        fs::rename(folder.join("new"), &program).unwrap();
        assert!(before.differs(&mark()));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn an_old_program_in_use_is_left_alone() {
        let (folder, program) = installed("old");
        let names: Vec<_> = old_programs(&program).collect();
        assert_eq!(names[0], folder.join("volumemouse-rs.old.exe"));
        assert_eq!(names[1], folder.join("volumemouse-rs.old2.exe"));
        // Not removed as a file, like a program that runs.
        fs::create_dir(&names[0]).unwrap();
        fs::write(&names[1], "older").unwrap();
        assert_eq!(old_programs(&program).find(|old| is_removed(old)).as_ref(), Some(&names[1]));
        assert!(names[0].exists() && !names[1].exists() && program.exists());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_app_a_program_runs_from() {
        let app = |path| app_of(Path::new(path)).map(|app| app.to_str().unwrap());
        assert_eq!(
            app("/Applications/V.app/Contents/MacOS/volumemouse-rs"),
            Some("/Applications/V.app")
        );
        assert_eq!(app("/usr/local/bin/volumemouse-rs"), None);
        assert_eq!(app("/a/V/Contents/MacOS/volumemouse-rs"), None);
        assert_eq!(app("/volumemouse-rs"), None);
        let app = |path| movable_app(Path::new(path)).map(|app| app.to_str().unwrap());
        assert_eq!(app("/A/V.app/Contents/MacOS/volumemouse-rs"), Ok("/A/V.app"));
        assert_eq!(app("/usr/local/bin/volumemouse-rs"), Err(Error::NoApp));
        let moved =
            "/private/var/folders/x/T/AppTranslocation/1-2/d/V.app/Contents/MacOS/volumemouse-rs";
        assert_eq!(app(moved), Err(Error::NotMoved));
    }

    #[test]
    fn a_look_is_due() {
        let now = 1_000_000_000;
        let due = |last, hours, starting| until_due(now, last, gap(hours, starting, 0)).as_secs();
        for starting in [true, false] {
            assert_eq!(due(None, 6, starting), 0);
            // By a clock that was wrong then.
            assert_eq!(due(Some(now + SLACK + 1), 6, starting), 0);
            assert_eq!(due(Some(u64::MAX), 6, starting), 0);
            assert_eq!(due(Some(0), 168, starting), 0);
        }
        assert_eq!(due(Some(now - 2 * HOUR), 6, false), 4 * HOUR);
        assert_eq!(due(Some(now - 2 * HOUR), 6, true), 0);
        assert_eq!(due(Some(now - HOUR + 1), 168, true), 1);
        assert_eq!(due(Some(now - HOUR), 168, true), 0);
        // The computer slept past it.
        assert_eq!(due(Some(now - 30 * HOUR), 24, false), 0);
        assert_eq!(due(Some(now + SLACK), 1, false), HOUR + SLACK);
    }

    #[test]
    fn a_failed_look_is_tried_again_soon() {
        for starting in [true, false] {
            let gaps = [1, 2, 3, 4, u32::MAX].map(|failed| gap(168, starting, failed));
            assert_eq!(gaps, [900, 1800, 3600, 3600, 3600]);
        }
        assert_eq!(gap(1, false, u32::MAX), HOUR);
    }

    #[test]
    fn an_error_names_the_server_alone() {
        let url = "https://api.github.com/repos/x".to_string();
        assert_eq!(Error::Status(url, 503).to_string(), "api.github.com answered 503");
    }

    #[derive(Clone, Default)]
    struct Fake(Arc<Mutex<Kept>>);

    #[derive(Default)]
    struct Kept {
        settings: Settings,
        looked: Option<u64>,
        told: Option<String>,
    }

    impl Store for Fake {
        fn settings(&self) -> Settings {
            self.0.lock().unwrap().settings
        }
        fn looked(&self) -> Option<u64> {
            self.0.lock().unwrap().looked
        }
        fn set_looked(&self, unix_seconds: u64) {
            self.0.lock().unwrap().looked = Some(unix_seconds);
        }
        fn told(&self) -> Option<String> {
            self.0.lock().unwrap().told.clone()
        }
        fn set_told(&self, version: &str) {
            self.0.lock().unwrap().told = Some(version.to_string());
        }
    }

    /// What a watch says, given what a look finds. It is asked for `ask`
    /// after its first event, or at once when there is to be none.
    fn said(
        store: &Fake,
        found: Result<Option<Release>, Error>,
        ask: Vec<Asked>,
        installed: Result<(), Error>,
    ) -> Vec<String> {
        let (tx, rx) = channel();
        let tx = RefCell::new(Some(tx));
        let ask = RefCell::new(ask);
        let events = RefCell::new(Vec::new());
        let end = || {
            // Dropped, which ends the watch once these are done.
            let tx = tx.borrow_mut().take();
            let ask = std::mem::take(&mut *ask.borrow_mut());
            ask.into_iter().for_each(|a| tx.iter().for_each(|tx| drop(tx.send(asked_again(&a)))));
        };
        let looks = store.settings().update_check && store.looked().is_none();
        if !looks {
            end();
        }
        let say = |event| {
            events.borrow_mut().push(match event {
                Event::Found { release, tell } => format!("found {} {tell}", release.version),
                Event::Installed(release) => format!("installed {}", release.version),
                Event::Failed(e) => format!("failed: {e}"),
            });
            end();
        };
        let check = || {
            if !matches!(found, Ok(Some(_))) {
                end();
            }
            found.clone()
        };
        watch(&rx, store, &say, check, |_| installed.clone(), Duration::ZERO);
        events.into_inner()
    }

    fn asked_again(asked: &Asked) -> Asked {
        match asked {
            Asked::SettingsChanged => Asked::SettingsChanged,
            Asked::Install(release) => Asked::Install(release.clone()),
        }
    }

    #[test]
    fn a_version_is_told_of_once() {
        let store = Fake::default();
        let look = |version: &str| {
            store.0.lock().unwrap().looked = None;
            said(&store, Ok(Some(release(version))), vec![], Ok(()))
        };
        assert_eq!(look("99.0.0"), ["found 99.0.0 true"]);
        assert_eq!(store.told().as_deref(), Some("99.0.0"));
        assert!(store.looked().is_some());
        assert_eq!(look("99.0.0"), ["found 99.0.0 false"]);
        assert_eq!(look("99.0.1"), ["found 99.0.1 true"]);
    }

    #[test]
    fn a_failed_look_says_nothing() {
        let store = Fake::default();
        assert!(said(&store, Err(Error::NoVersion), vec![], Ok(())).is_empty());
        assert_eq!((store.looked(), store.told()), (None, None));
        assert!(said(&store, Ok(None), vec![], Ok(())).is_empty());
        assert!(store.looked().is_some());
    }

    #[test]
    fn no_look_when_turned_off_or_just_done() {
        let found = || Ok(Some(release("99.0.0")));
        let store = Fake::default();
        store.0.lock().unwrap().settings.update_check = false;
        assert!(said(&store, found(), vec![Asked::SettingsChanged], Ok(())).is_empty());
        assert_eq!(store.looked(), None);
        let store = Fake::default();
        store.set_looked(unix_now());
        assert!(said(&store, found(), vec![Asked::SettingsChanged], Ok(())).is_empty());
    }

    #[test]
    fn an_install_is_done_once() {
        let store = Fake::default();
        store.0.lock().unwrap().settings.update_check = false;
        let twice = || vec![Asked::Install(release("99.0.0")), Asked::Install(release("99.0.0"))];
        let install = |done| said(&store, Ok(None), twice(), done);
        assert_eq!(install(Ok(())), ["installed 99.0.0"]);
        assert_eq!(install(Err(Error::Busy)), ["failed: another update is in progress"]);
    }

    /// Replaces the test program itself: target/update-test/run.sh runs it
    /// on a copy.
    #[cfg(feature = "dev")]
    #[test]
    #[ignore]
    fn takes_the_release_of_volumemouse_latest() {
        clean_old();
        let result = match check() {
            Ok(Some(release)) => {
                install(&release).map(|()| format!("installed {}", release.version))
            }
            Ok(None) => Ok("up to date".to_string()),
            Err(e) => Err(e),
        };
        println!("result: {}", result.unwrap_or_else(|e| format!("failed: {e}")));
    }
}
