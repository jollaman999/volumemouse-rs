<h1 align="center">volumemouse-rs</h1>

<p align="center">Control the volume with the mouse wheel over the Windows taskbar, a Linux desktop's panel or the macOS menu bar.</p>

<p align="center">English | <a href="README.ko.md">한국어</a> | <a href="README.ja.md">日本語</a> | <a href="README.zh-CN.md">简体中文</a></p>

<p align="center">
  <img src="docs/demo.gif" alt="The wheel over the taskbar turns the volume up and down in a small bar above it; the bar is dragged to set the volume, and its speaker is clicked to mute and unmute; in the settings, Ctrl+Alt+Up, Ctrl+Alt+Down and Ctrl+Alt with the wheel are set as hotkeys, which then change the volume away from the taskbar; the bar is made a vertical one with a dark, see-through background, then the theme is set to dark" width="640" />
</p>

Turn the wheel with the cursor over the taskbar (on any monitor) and the
system volume goes up or down. The wheel anywhere else is left alone, unless
you set keys that make it work everywhere while they are held.

| System | What you install | Where the wheel works |
| --- | --- | --- |
| Windows 10 and 11, x86-64 | `volumemouse-rs.exe` | the taskbar |
| Linux with GNOME 50 or 51 | a GNOME Shell extension | the top bar |
| Linux with KDE Plasma, XFCE, Cinnamon, MATE and others, x86-64 | `volumemouse-rs` | the panel on X11, the program's own icon on Wayland |
| macOS 15 or later | `volumemouse-rs.app` | the menu bar |

## Small and light

- On Windows it is one `volumemouse-rs.exe` of about 8 MB, most of it the
  settings window. Nothing to install and no runtime: it uses only DLLs that
  come with Windows.
- The settings window is a process of its own and ends when you close it, so
  it takes no memory otherwise.
- On Windows it creates no files besides those of an [update](#updates): the
  settings are values in the registry.

## No hook in the way

Tools that do this often install a low-level mouse hook (`WH_MOUSE_LL`) for
as long as they run. Windows then calls the hook for every mouse event of
every program and waits for it, so each move, click and `SendInput` call pays
for it. Programs that move the cursor or inject input often, such as remote
control and KVM software, slow down noticeably.

volumemouse-rs reads the mouse through Raw Input instead
(`RegisterRawInputDevices` with `RIDEV_INPUTSINK`). Windows posts a copy of
each event to volumemouse-rs and does not wait for it. On a wheel event it
checks the window under the cursor; when that is the taskbar it changes the
default output device's master volume through Core Audio.

There is one exception. Over its own speaker icon Windows 11 changes the
volume too, so a notch would count twice and take a mute off. Only while the
cursor is on that icon or right next to it, volumemouse-rs installs the hook
to keep the notch from Windows, and it removes the hook when the cursor
leaves. The same goes for the keys that make the wheel work everywhere: once
you set them, volumemouse-rs also reads which keys are held, and installs the
hook only while just those are.

It injects no DLL, runs no script and changes no other process.

## Use

### Windows

Put `volumemouse-rs.exe` in a folder of its own, not among other downloads:
Windows looks for some DLLs next to a program first, so one that something
else left there would be loaded too.

Run `volumemouse-rs.exe`. A speaker icon appears in the notification area.
Click it for the menu, or click it with the middle button to mute:

- **Version**: the version; click it to open this page
- **Update to** a version: there when a new one is out; see [Updates](#updates)
- **Volume step**: 1, 2 (default), 5 or 10 percent per wheel notch
- **Show the volume**: a small bar near the cursor for a moment after a change.
  Click or drag the bar to set the volume, click the speaker to mute or
  unmute. It stays while the cursor is on it, and the wheel works there too
- **Keep muted**: on by default, so a mute you turned on stays when the volume
  goes up. When off, raising the volume unmutes. Either way, reaching 0 mutes
  and going up from there unmutes again
- **Output device**: the device that plays the sound
- **Settings**: opens the settings window
- **Start at sign-in**: adds or removes the program under
  `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`
- **Exit**

### Settings window

- **General**: any volume step from 1 to 20 percent, a maximum volume that
  volumemouse-rs does not go over, the language, and a light or a dark theme
  for this window and the volume window. The theme follows the system at first
- **Volume window**: a horizontal bar, a vertical bar, only the number, or
  nothing; its position, its size, how long it stays, and the color of the bar.
  The background is the theme's or a color of your own, and its opacity goes
  from 20 to 100 percent; the number, the speaker and the bar stay solid. A
  preview shows each change
- **Hotkeys**: volume up, volume down, mute, mute the microphone, and the next
  output device. None is set at first. Click a field and press a key,
  alone or with Ctrl, Alt, Shift or Win, such as Ctrl+Alt+Up. Other programs
  no longer get that key, so an arrow or a letter alone is lost to them. One
  that another program uses is shown in red, and works within a few seconds after
  that program lets go of it. Windows keeps F12 alone for debuggers, but F12
  with Ctrl, Alt or Shift works
- **Wheel anywhere**, below the hotkeys: keys that make the wheel change the volume
  anywhere on the screen. Click the field, hold one or more of Ctrl, Alt,
  Shift and Win, and turn the wheel
- **Updates**: the version, a button to look for a new one, and whether and how
  often volumemouse-rs looks by itself. A red dot on the tab tells of a new
  version found

Changes apply at once. On Windows the settings are kept in
`HKCU\Software\volumemouse-rs`. The language follows the system, or is
chosen under General: English, Korean, Japanese, Simplified Chinese,
Traditional Chinese, German, French or Spanish.

### Updates

volumemouse-rs asks GitHub for the latest release shortly after it starts and
every 6 hours, or every hour, 12 hours, day or week. The settings window looks
too when it opens. A new version is announced once and then offered in the
menu and the settings window. Nothing is downloaded or installed until you
click it. macOS shows no notification, only the offers. A look that fails, such
as without a network, is tried again after 15 minutes, then 30, then every hour.

An update downloads the file for your system from the release over HTTPS,
checks its SHA-256 against the release's `SHA256SUMS`, puts it in place of the
program and starts it again, with the settings window if that is open. If
anything fails, the program stays as it was and you can open the download page.
An update does not check who signed the file, so it does not protect you if the
release on GitHub itself is tampered with.

This is the only thing volumemouse-rs uses the internet for, and it sends
nothing but the request, which names its version. To turn it off, switch off
**Check automatically** under Updates in the settings; it then connects only
when you click **Check now** or an update.

- Version 0.2.0 and older do not look for updates: download the new version by
  hand once.
- The GNOME extension only tells you of a new version and opens the download
  page, from which you install it as below. Its settings have **Check now** too.
- The program's folder has to be writable for you, and on macOS the program
  has to run from `volumemouse-rs.app`.

### GNOME

On GNOME an ordinary program can neither get the wheel over the top bar nor
choose where its volume window goes. So this is an extension, which runs inside
GNOME Shell, and not a program of its own.

```sh
gnome-extensions install --force volumemouse@jollaman999.github.io.shell-extension.zip
```

Log out and in again, then turn it on:

```sh
gnome-extensions enable volumemouse@jollaman999.github.io
```

Its speaker icon in the top bar has the same menu and settings, but without
**Start at sign-in** and **Exit**: turn the extension on or off instead. While
it is on, it starts when you sign in.

### Other Linux desktops

```sh
tar xf volumemouse-rs-linux-x86_64.tar.gz
cd volumemouse-rs-linux-x86_64
install -Dm755 volumemouse-rs ~/.local/bin/volumemouse-rs
install -Dm644 volumemouse-rs.desktop -t ~/.local/share/applications
install -Dm644 volumemouse-rs.png -t ~/.local/share/icons/hicolor/256x256/apps
```

Start volumemouse-rs from the menu of programs. It needs glibc 2.31 or newer
and PulseAudio or PipeWire. Its speaker icon in the panel has the same menu
and settings. The settings are kept in `~/.config/volumemouse-rs`. On GNOME
use the extension instead.

On MATE and Cinnamon a left click opens the settings and a right click the
menu. Cinnamon needs the package `xapp-sn-watcher` to show the icon. MATE shows
it once its panel is told to:

```sh
gsettings set org.mate.panel enable-sni-support true
mate-panel --replace &
```

### macOS

Unzip `volumemouse-rs-mac.zip`, move `volumemouse-rs.app` to Applications and
open it. Apple has not notarized the app, so macOS blocks it the first time:
open System Settings > Privacy & Security, click Open Anyway and enter an
administrator's password.

Its speaker icon in the menu bar has the same menu and settings. The app asks
for no permission. The settings are kept in the app's preferences.

## Limits

Windows:

- A notch in the very moment the cursor lands on Windows' own speaker icon,
  within about half a millisecond, still goes to Windows. That one notch
  changes the volume by 2 percent and takes a mute off.
- While a window of an elevated program (such as Task Manager) is in front,
  Windows delivers no mouse input and no hotkeys to a program that is not
  elevated, so nothing happens until another window is in front.
- Windows has no public way to switch the output device. volumemouse-rs uses
  the interface that Windows' own settings use, which an update of Windows may
  change.

macOS:

- With the keys for the wheel held, the window under the cursor scrolls too.
  Keeping the wheel from it would need a permission the app does not ask for.

Other Linux desktops:

- On X11 the wheel over the panel no longer reaches the panel itself, so it
  does not switch workspaces or windows there.
- On Wayland a program cannot see the wheel over the panel. It works over
  volumemouse-rs' own icon only, and there are no keys to make it work
  everywhere.
- On Wayland hotkeys need a desktop that offers them to programs, such as KDE
  Plasma, which asks you to confirm them.

GNOME:

- After a click with the keys for the wheel held, the wheel goes to the window
  again until the keys are pressed anew.
- When GNOME handles a volume key late, a notch turned meanwhile can be lost.

## Antivirus

Microsoft Defender and other antivirus programs may report
`volumemouse-rs.exe` as a trojan and remove it. That is a false positive: the
program injects nothing, runs no script and uses a mouse hook only at Windows'
speaker icon and while the keys you set for the wheel are held ([why](#no-hook-in-the-way)). Its source is here, and each
release lists the SHA-256 of its files in `SHA256SUMS`. To keep it, open
Windows Security > Virus & threat protection > Protection history, pick the
entry and choose Actions > Allow on device, or build it yourself.

## Build

The Windows program is cross-built on Linux in a container that has Rust
and the mingw-w64 toolchain:

```sh
make image     # once: the container image
make windows   # dist/volumemouse-rs.exe
make sign-windows   # signs it with a self-signed certificate, if there is one; make sums does this too
make linux     # dist/volumemouse-rs-linux-x86_64.tar.gz, and the program alone for updates
make test      # unit tests
make -C gnome all   # the GNOME extension's tests and archive; needs gjs, glib-compile-schemas and zip
make sums      # dist/SHA256SUMS, once all files of a release are in dist
make lock      # update Cargo.lock
```

`IMAGE` names another container image (`make windows IMAGE=...`). The build
runs `x86_64-w64-mingw32-windres` (or `WINDRES`) for the icon, the manifest
and the version information.

## License

Apache License 2.0. See [LICENSE](LICENSE).
