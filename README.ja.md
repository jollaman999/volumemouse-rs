<h1 align="center">volumemouse-rs</h1>

<p align="center">グローバルなマウスフックを使わずに、Windows のタスクバー上でマウスホイールを回して音量を調整します。</p>

<p align="center"><a href="README.md">English</a> | <a href="README.ko.md">한국어</a> | 日本語 | <a href="README.zh-CN.md">简体中文</a></p>

カーソルをタスクバー(どのモニターでも)の上に置いてホイールを回すと、システムの音量が上下します。
それ以外の場所でのホイール操作には手を出しません。

## フックを使わない理由

この種のツールは低レベルマウスフック(`WH_MOUSE_LL`)を使うことがよくあります。すると Windows は
すべてのプログラムのマウスイベントごとにそのフックを呼び出し、終わるまで待ちます。そのため、カーソルの
移動、クリック、`SendInput` の呼び出しの一つ一つがその分遅くなります。リモート操作や KVM
ソフトウェアのように、カーソルを頻繁に動かしたり入力を頻繁に送ったりするプログラムは目に見えて遅くなります。

volumemouse は代わりに Raw Input(`RIDEV_INPUTSINK` を指定した `RegisterRawInputDevices`)で
マウスを読み取ります。Windows はイベントのコピーを volumemouse に送るだけで、待ちません。
ホイールのイベントが来ると、カーソルの下のウィンドウ(`WindowFromPoint`)を調べ、それがタスクバー
(`Shell_TrayWnd` または `Shell_SecondaryTrayWnd`)であれば、Core Audio(`IAudioEndpointVolume`)
で既定の出力デバイスのマスター音量を変更します。

フックを使わず、DLL を注入せず、スクリプトを実行せず、ほかのプロセスに手を加えません。

## 使い方

`volumemouse.exe` を実行すると、通知領域にスピーカーのアイコンが表示されます。アイコンをクリックするとメニューが開きます。

- **バージョン**: バージョンを表示します。クリックするとこのページを開きます
- **音量のステップ**: ホイール 1 目盛りあたり 1、2(既定)、5、10 パーセント
- **変更した音量を表示**: 音量が変わると、カーソルの近くに小さなバーを少しの間表示します。
  ホイールを回し続けている間は同じ位置にとどまります
- **サインイン時に起動**: `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` に
  プログラムを登録または削除します
- **終了**

音量キーと同じく、ホイールを上に回すとミュートが解除されます。設定は
`HKCU\Software\volumemouse-rs` に保存されます。メニューは Windows の表示言語に合わせて英語、
韓国語、日本語、简体中文(繁体字中国語の Windows でも)のいずれかで表示され、それ以外の言語では英語になります。

## 制限

- Raw Input はホイールを横取りできないため、タスクバーにもそのままホイールが届きます。タスクバー自体が
  ホイールに反応する場所では、両方が起こります。
- 管理者として実行されたプログラム(タスク マネージャーなど)のウィンドウが前面にある間は、Windows が
  管理者でないプログラムにマウス入力を届けないため、ほかのウィンドウが前面に来るまで何も起こりません。

## ビルド

Windows 版は、Linux 上で Rust と mingw-w64 ツールチェーンの入ったコンテナでクロスビルドします。

```sh
make windows   # dist/volumemouse.exe
make test      # ユニットテスト
make lock      # Cargo.lock を更新
```

`IMAGE` でコンテナイメージを指定します(`make windows IMAGE=...`)。ビルドでは、アイコン、
マニフェスト、バージョン情報を埋め込むために `x86_64-w64-mingw32-windres`(または `WINDRES`)を実行します。

## ライセンス

Apache License 2.0。[LICENSE](LICENSE) を参照してください。
