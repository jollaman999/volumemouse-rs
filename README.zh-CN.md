<h1 align="center">volumemouse-rs</h1>

<p align="center">在 Windows 任务栏、Linux 桌面的面板或 macOS 菜单栏上滚动鼠标滚轮即可调节音量。</p>

<p align="center"><a href="README.md">English</a> | <a href="README.ko.md">한국어</a> | <a href="README.ja.md">日本語</a> | 简体中文</p>

<p align="center">
  <img src="docs/demo.gif" alt="在任务栏上滚动滚轮调节音量，上方显示小音量条；拖动音量条设置音量，点击扬声器静音和取消静音；在设置中将 Ctrl+Alt+Up、Ctrl+Alt+Down 和 Ctrl+Alt+滚轮设为快捷键后，在任务栏之外也能调节音量；再将样式改为竖条，背景改为深色半透明，最后将主题改为深色" width="640" />
</p>

将光标放在任务栏（任意显示器）上滚动滚轮，系统音量就会升高或降低。在其他位置滚动滚轮不受影响。
如果设置了修饰键，按住时在任何位置都能调节音量。

| 系统 | 需要安装 | 滚轮生效的位置 |
| --- | --- | --- |
| Windows 10、11（x86-64） | `volumemouse-rs.exe` | 任务栏 |
| 使用 GNOME 50 或 51 的 Linux | GNOME Shell 扩展 | 顶栏 |
| 使用 KDE Plasma、XFCE、Cinnamon、MATE 等桌面的 Linux（x86-64） | `volumemouse-rs` | X11 上为面板，Wayland 上为本程序的图标 |
| macOS 15 或更高版本 | `volumemouse-rs.app` | 菜单栏 |

## 小巧轻量

- 在 Windows 上只有一个约 8 MB 的 `volumemouse-rs.exe`，其中大部分是设置窗口。无需安装，
  也无需额外的运行库：它只使用 Windows 自带的 DLL。
- 设置窗口是独立的进程，关闭后即结束，平时不占用内存。
- 在 Windows 上，除[更新](#更新)时以外不创建任何文件：设置保存为注册表值。

## 不让钩子拖慢其他程序

这类工具通常会在运行期间一直挂着低级鼠标钩子（`WH_MOUSE_LL`）。这样一来，Windows 会在每个程序的每个
鼠标事件上调用该钩子并等待它完成，因此每次光标移动、点击和 `SendInput` 调用都会因此变慢。远程控制和
KVM 软件这类频繁移动光标或注入输入的程序会明显变慢。

volumemouse-rs 改用 Raw Input（带 `RIDEV_INPUTSINK` 的 `RegisterRawInputDevices`）读取鼠标。
Windows 只是把事件的副本发给 volumemouse-rs，并不等待它。收到滚轮事件时，它会查看光标下的窗口；
如果是任务栏，就通过 Core Audio 调节默认输出设备的主音量。

有一个例外：在 Windows 11 自带的扬声器图标上滚动时，Windows 自己也会调整音量，一格会被算两次，静音也会
被取消。因此，只有当光标位于该图标上或紧挨着它时，volumemouse-rs 才会安装钩子，不让这一格传给
Windows；光标离开后就移除钩子。让滚轮在任何位置都生效的修饰键也是如此：设置之后，它还会读取哪些键被按住，
并且只在恰好按住这些键时才安装钩子。

它不注入 DLL、不运行脚本，也不修改其他进程。

## 使用方法

### Windows

请把 `volumemouse-rs.exe` 放在单独的文件夹里，不要留在下载文件夹中：Windows 会先在程序所在的文件夹里查找
部分 DLL，其他程序留在那里的 DLL 也可能被加载。

运行 `volumemouse-rs.exe`，通知区域会出现一个扬声器图标。点击图标打开菜单，用鼠标中键点击可静音或取消静音：

- **版本**：显示版本号，点击后打开本页面
- **更新到**某个版本：有新版本时出现，参见[更新](#更新)
- **音量步长**：滚轮每格 1、2（默认）、5 或 10 个百分点
- **显示调整后的音量**：音量变化后，在光标附近短暂显示一个小音量条。点击或拖动音量条可设置音量，
  点击扬声器可静音或取消静音。光标停在上面时它不会消失，在上面滚动滚轮也能调节
- **保持静音**：默认开启，自己设置的静音在调高音量时保持不变。关闭后，调高音量会取消静音。
  无论哪种设置，音量降到 0 时都会静音，从 0 调高时会取消静音
- **输出设备**：选择播放声音的设备
- **设置**：打开设置窗口
- **登录时启动**：在 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` 中添加或删除本程序
- **退出**

### 设置窗口

- **常规**：音量步长可设为 1 到 20 个百分点，还可设置 volumemouse-rs 不会超过的最大音量、界面语言，以及设置窗口和
  音量窗口共用的浅色或深色主题。主题默认跟随系统
- **音量窗口**：可选水平条、垂直条、仅数字或关闭，并设置位置、大小、显示时间和音量条颜色。背景可用主题色或自选颜色，
  不透明度可设为 20% 到 100%。只有背景会变透明，数字、扬声器和音量条保持清晰。更改会立即显示在预览中
- **快捷键**：增大音量、减小音量、静音、麦克风静音、下一个输出设备。初始时均未设置。点击输入框，单独按一个键，或与
  Ctrl、Alt、Shift、Win 一起按，即可设置（例如 Ctrl+Alt+Up）。其他程序不会再收到该按键，因此单独设置方向键或字母键后，
  在别处就无法使用它。被其他程序占用的快捷键显示为红色，该程序释放后几秒内生效。Windows 把单独的 F12 留给调试器使用，但 F12 与 Ctrl、Alt 或
  Shift 组合可以使用
- 快捷键下方的**任意位置滚轮调音量**：按住后可在屏幕任何位置用滚轮调节音量的修饰键。点击输入框，按住 Ctrl、Alt、Shift、Win 中的至少一个并滚动滚轮即可设置
- **更新**：显示版本号，可立即检查新版本，并设置是否自动检查以及检查间隔。
  发现新版本时，标签上会显示红点

更改立即生效。在 Windows 上，设置保存在 `HKCU\Software\volumemouse-rs`。界面语言跟随系统，
也可以在“常规”中选择：英语、韩语、日语、简体中文、繁体中文、德语、法语或西班牙语。

### 更新

volumemouse-rs 在启动后不久以及之后每 6 小时向 GitHub 查询最新版本，间隔也可以设为 1 小时、12 小时、1 天或
1 周。设置窗口打开时也会检查。有新版本时只通知一次，之后在菜单和设置窗口中提供更新。在您点击之前，不会下载
或安装任何东西。在 macOS 上不发通知，只在菜单和设置窗口中显示。
如果检查失败（例如没有网络），会在 15 分钟后、再过 30 分钟，之后每小时重试一次。

点击更新后，它通过 HTTPS 从该版本下载适合您系统的文件，核对其 SHA-256 与该版本的 `SHA256SUMS` 是否一致，
然后替换程序并重新启动；已打开的设置窗口也会以新版本重新打开。任何一步失败，程序都保持原样，您可以打开下载页面。更新时不检查文件由谁签名，因此如果 GitHub 上的
版本本身被篡改，这项检查无法防范。

volumemouse-rs 只为此访问互联网，除了包含自身版本号的请求外不发送任何内容。要关闭它，请在设置的“更新”中关闭
**自动检查**；之后只有点击 **立即检查** 或更新时才会联网。

- 0.2.0 及更早的版本不会检查更新：请手动下载一次新版本。
- GNOME 扩展只会通知有新版本并打开下载页面，请按下面的方法安装。它的设置中也有 **立即检查**。
- 您需要对程序所在的文件夹有写入权限；在 macOS 上，程序必须从 `volumemouse-rs.app` 运行。

### GNOME

在 GNOME 上，普通程序无法接收顶栏上的滚轮，也无法决定音量窗口的位置。因此这里提供的不是独立程序，而是在 GNOME Shell 内运行的扩展。

```sh
gnome-extensions install --force volumemouse@jollaman999.github.io.shell-extension.zip
```

注销并重新登录，然后启用：

```sh
gnome-extensions enable volumemouse@jollaman999.github.io
```

顶栏上的扬声器图标提供相同的菜单和设置，但没有“登录时启动”和“退出”，请改为启用或停用扩展。
启用后，登录时会自动启动。

### 其他 Linux 桌面

```sh
tar xf volumemouse-rs-linux-x86_64.tar.gz
cd volumemouse-rs-linux-x86_64
install -Dm755 volumemouse-rs ~/.local/bin/volumemouse-rs
install -Dm644 volumemouse-rs.desktop -t ~/.local/share/applications
install -Dm644 volumemouse-rs.png -t ~/.local/share/icons/hicolor/256x256/apps
```

从应用程序菜单启动 volumemouse-rs。需要 glibc 2.31 或更高版本，以及 PulseAudio 或 PipeWire。面板上的扬声器
图标提供相同的菜单和设置，设置保存在 `~/.config/volumemouse-rs`。在 GNOME 上请使用扩展。

在 MATE 和 Cinnamon 上，左键打开设置，右键打开菜单。Cinnamon 需要安装软件包 `xapp-sn-watcher` 才会显示图标。
在 MATE 上，需要先这样启用面板的设置，图标才会显示：

```sh
gsettings set org.mate.panel enable-sni-support true
mate-panel --replace &
```

### macOS

解压 `volumemouse-rs-mac.zip`，把 `volumemouse-rs.app` 移到“应用程序”文件夹并打开。该应用未经 Apple
公证，因此 macOS 首次会阻止它：请打开“系统设置”>“隐私与安全性”，点击“仍要打开”并输入管理员密码。

菜单栏上的扬声器图标提供相同的菜单和设置。应用不需要任何权限，设置保存在应用的偏好设置中。

## 限制

Windows：

- 光标刚落到 Windows 自带的扬声器图标上的瞬间（约 0.5 毫秒内）滚动的一格仍会传给 Windows。
  这一格会使音量变化 2 个百分点，并取消静音。
- 当以管理员身份运行的程序（如任务管理器）的窗口位于前台时，Windows 不会把鼠标输入和快捷键发给非管理员程序，
  因此在其他窗口来到前台之前不会有任何反应。
- Windows 没有公开的方法来切换输出设备。volumemouse-rs 使用 Windows 设置所用的接口，
  Windows 更新可能会改变它。

macOS：

- 按住修饰键滚动时，光标下的窗口也会滚动。要阻止它需要权限，而本应用不请求任何权限。

其他 Linux 桌面：

- 在 X11 上，面板上的滚轮不再传给面板本身，因此无法在那里用滚轮切换工作区或窗口。
- 在 Wayland 上，程序看不到面板上的滚轮，只在 volumemouse-rs 自己的图标上生效，也无法设置让滚轮在任何位置生效的修饰键。
- 在 Wayland 上，快捷键需要桌面向程序提供支持，例如 KDE Plasma，桌面会请您确认。

GNOME：

- 按住修饰键点击后，滚轮会传给窗口，直到重新按下这些键。
- 如果 GNOME 处理音量键较慢，期间滚动的一格可能会丢失。

## 杀毒软件

Microsoft Defender 等杀毒软件可能会把 `volumemouse-rs.exe` 报为木马并删除。这是误报：本程序
不注入任何东西，也不运行脚本，只在 Windows 的扬声器图标处以及按住滚轮修饰键期间使用鼠标钩子（[原因](#不让钩子拖慢其他程序)）。
源代码就在本仓库，每个版本都在 `SHA256SUMS` 中列出文件的 SHA-256。要继续使用，请打开 Windows 安全中心 >
病毒和威胁防护 > 保护历史记录，选中该项，然后选择操作 > 在设备上允许，或者自行构建。

## 构建

Windows 程序在 Linux 上通过装有 Rust 和 mingw-w64 工具链的容器交叉编译：

```sh
make image     # 只需一次：容器镜像
make windows   # dist/volumemouse-rs.exe
make sign-windows   # 有自签名证书时用它签名；make sums 也会执行
make linux     # dist/volumemouse-rs-linux-x86_64.tar.gz，以及供更新使用的可执行文件
make test      # 单元测试
make -C gnome all   # GNOME 扩展的测试和压缩包，需要 gjs、glib-compile-schemas 和 zip
make sums      # dist/SHA256SUMS，需要发布的文件都已在 dist 中
make lock      # 更新 Cargo.lock
```

用 `IMAGE` 可以换用其他容器镜像（`make windows IMAGE=...`）。构建时会运行 `x86_64-w64-mingw32-windres`
（或 `WINDRES`）来嵌入图标、清单和版本信息。

## 许可证

Apache License 2.0。参见 [LICENSE](LICENSE)。
