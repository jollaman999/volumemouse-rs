<h1 align="center">volumemouse-rs</h1>

<p align="center">无需全局鼠标钩子，在 Windows 任务栏上滚动鼠标滚轮即可调节音量。</p>

<p align="center"><a href="README.md">English</a> | <a href="README.ko.md">한국어</a> | <a href="README.ja.md">日本語</a> | 简体中文</p>

<p align="center">
  <img src="docs/demo.gif" alt="在任务栏上滚动滚轮调节音量，上方显示小音量条；点击和拖动音量条设置音量，点击扬声器静音和取消静音" width="520" />
</p>

将光标放在任务栏（任意显示器）上滚动滚轮，系统音量就会升高或降低。在其他位置滚动滚轮不受影响。

## 小巧轻量

- 只有一个约 320 KB 的 `volumemouse-rs.exe`。无需安装，也无需额外的运行库：
  它只使用 Windows 自带的 DLL。
- 不轮询：没有任何事情发生时，连计时器都不运行。它只等待鼠标输入和菜单操作，
  不在其他程序的输入路径中插入任何东西。
- 不创建任何文件：设置保存为注册表值。

## 为什么不用钩子

这类工具通常会安装低级鼠标钩子（`WH_MOUSE_LL`）。这样一来，Windows 会在每个程序的每个鼠标事件上
调用该钩子并等待它完成，因此每次光标移动、点击和 `SendInput` 调用都会因此变慢。远程控制和 KVM
软件这类频繁移动光标或注入输入的程序会明显变慢。

volumemouse-rs 改用 Raw Input（带 `RIDEV_INPUTSINK` 的 `RegisterRawInputDevices`）读取鼠标。
Windows 只是把事件的副本发给 volumemouse-rs，并不等待它。收到滚轮事件时，它会查看光标下的窗口
（`WindowFromPoint`）；如果是任务栏（`Shell_TrayWnd` 或 `Shell_SecondaryTrayWnd`），就通过
Core Audio（`IAudioEndpointVolume`）调节默认输出设备的主音量。

它不安装钩子、不注入 DLL、不运行脚本，也不修改其他进程。

## 使用方法

运行 `volumemouse-rs.exe`，通知区域会出现一个扬声器图标。点击图标打开菜单：

- **版本**：显示版本号，点击后打开本页面
- **音量步长**：滚轮每格 1、2（默认）、5 或 10 个百分点
- **显示调整后的音量**：音量变化后，在光标附近短暂显示一个小音量条；持续滚动滚轮时它保持在原位。
  点击或拖动音量条可设置音量，点击扬声器可静音或取消静音。光标停在上面时它不会消失，在上面滚动滚轮也能调节
- **保持静音**：默认开启，自己设置的静音在调高音量时保持不变。关闭后，调高音量会取消静音。
  无论哪种设置，音量降到 0 时都会静音，从 0 调高时会取消静音
- **登录时启动**：在 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` 中添加或删除本程序
- **退出**

设置保存在 `HKCU\Software\volumemouse-rs`。菜单语言跟随
Windows 显示语言，为英语、韩语、日语或简体中文（繁体中文 Windows 也显示简体中文）之一，其他语言显示英语。

## 限制

- Raw Input 无法拦截滚轮，因此任务栏仍会收到滚轮事件。在任务栏本身会响应滚轮的位置，两者都会发生。
- 在 Windows 11 自带的扬声器图标上，Windows 也会因同一格滚动而调整音量。本程序会立即将其还原，
  因此一格只算一次，静音也会保持，但可能会短暂出声。在任务栏上滚动后的半秒内，
  音量键或其他程序所做的更改也会被还原。
- 当以管理员身份运行的程序（如任务管理器）的窗口位于前台时，Windows 不会把鼠标输入发给非管理员程序，
  因此在其他窗口来到前台之前不会有任何反应。

## 杀毒软件

Microsoft Defender 等杀毒软件可能会把 `volumemouse-rs.exe` 报为木马并删除。这是误报：本程序
不安装钩子、不注入任何东西、也不运行脚本；源代码就在本仓库，每个版本都在 `SHA256SUMS` 中列出
文件的 SHA-256。要继续使用，请打开 Windows 安全中心 > 病毒和威胁防护 > 保护历史记录，选中该项，
然后选择操作 > 在设备上允许，或者自行构建。

## 构建

Windows 程序在 Linux 上通过装有 Rust 和 mingw-w64 工具链的容器交叉编译：

```sh
make windows   # dist/volumemouse-rs.exe
make test      # 单元测试
make lock      # 更新 Cargo.lock
```

用 `IMAGE` 指定容器镜像（`make windows IMAGE=...`）。构建时会运行 `x86_64-w64-mingw32-windres`
（或 `WINDRES`）来嵌入图标、清单和版本信息。

## 许可证

Apache License 2.0。参见 [LICENSE](LICENSE)。
