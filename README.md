<h1 align="center">volumemouse-rs</h1>

<p align="center">Control the volume with the mouse wheel over the Windows taskbar, without a global mouse hook.</p>

<p align="center">English | <a href="README.ko.md">한국어</a> | <a href="README.ja.md">日本語</a> | <a href="README.zh-CN.md">简体中文</a></p>

<p align="center">
  <img src="docs/demo.gif" alt="The wheel over the taskbar turns the volume up and down in a small bar above it; the bar is clicked and dragged to set the volume, and its speaker is clicked to mute and unmute" width="520" />
</p>

Turn the wheel with the cursor over the taskbar (on any monitor) and the
system volume goes up or down. The wheel anywhere else is left alone.

## Small and light

- One `volumemouse-rs.exe` of about 320 KB. Nothing to install and no runtime:
  it uses only DLLs that come with Windows.
- No polling: no timer runs while nothing happens. It waits for mouse input
  and its menu, and puts nothing in the input path of other programs.
- It creates no files: the settings are values in the registry.

## Why no hook

Tools that do this often install a low-level mouse hook (`WH_MOUSE_LL`).
Windows then calls the hook for every mouse event of every program and waits
for it, so each move, click and `SendInput` call pays for it. Programs that
move the cursor or inject input often, such as remote control and KVM
software, slow down noticeably.

volumemouse-rs reads the mouse through Raw Input instead
(`RegisterRawInputDevices` with `RIDEV_INPUTSINK`). Windows posts a copy of
each event to volumemouse-rs and does not wait for it. On a wheel event it
checks the window under the cursor (`WindowFromPoint`); when that is the
taskbar (`Shell_TrayWnd` or `Shell_SecondaryTrayWnd`) it changes the default
output device's master volume through Core Audio (`IAudioEndpointVolume`).

It installs no hook, injects no DLL, runs no script and changes no other
process.

## Use

Run `volumemouse-rs.exe`. A speaker icon appears in the notification area; click
it for the menu:

- **Version**: the version; click it to open this page
- **Volume step**: 1, 2 (default), 5 or 10 percent per wheel notch
- **Show the volume**: a small bar near the cursor for a moment after a change;
  it stays in place while the wheel keeps turning. Click or drag the bar to set
  the volume, click the speaker to mute or unmute. It stays while the cursor is
  on it, and the wheel works there too
- **Keep muted**: on by default, so a mute you turned on stays when the volume
  goes up. When off, raising the volume unmutes. Either way, reaching 0 mutes
  and going up from there unmutes again
- **Start at sign-in**: adds or removes the program under
  `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`
- **Exit**

Settings are kept in
`HKCU\Software\volumemouse-rs`. The menu follows the Windows display
language: English, Korean, Japanese or Simplified Chinese (also on a
Traditional Chinese Windows); any other language gets English.

## Limits

- Raw Input cannot swallow the wheel, so the taskbar still gets it too. Where
  the taskbar itself reacts to the wheel, both happen.
- Over its own speaker icon Windows 11 changes the volume for the same notch.
  The program puts that back at once, so a notch counts once and the mute stays,
  though the sound may come through for a moment. For half a second after each
  notch over the taskbar, it also puts back changes made by volume keys or other
  programs.
- While a window of an elevated program (such as Task Manager) is in front,
  Windows delivers no mouse input to a program that is not elevated, so
  nothing happens until another window is in front.

## Antivirus

Microsoft Defender and other antivirus programs may report
`volumemouse-rs.exe` as a trojan and remove it. That is a false positive: the
program installs no hook, injects nothing and runs no script, its source is
here, and each release lists the SHA-256 of its files in `SHA256SUMS`. To keep
it, open Windows Security > Virus & threat protection > Protection history,
pick the entry and choose Actions > Allow on device, or build it yourself.

## Build

The Windows program is cross-built on Linux in a container that has Rust
and the mingw-w64 toolchain:

```sh
make windows   # dist/volumemouse-rs.exe
make test      # unit tests
make lock      # update Cargo.lock
```

`IMAGE` names the container image (`make windows IMAGE=...`). The build
runs `x86_64-w64-mingw32-windres` (or `WINDRES`) for the icon, the manifest
and the version information.

## License

Apache License 2.0. See [LICENSE](LICENSE).
