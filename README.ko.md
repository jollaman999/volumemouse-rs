<h1 align="center">volumemouse-rs</h1>

<p align="center">Windows 작업 표시줄, Linux 데스크톱의 패널, macOS 메뉴 막대 위에서 마우스 휠로 볼륨을 조절합니다.</p>

<p align="center"><a href="README.md">English</a> | 한국어 | <a href="README.ja.md">日本語</a> | <a href="README.zh-CN.md">简体中文</a></p>

<p align="center">
  <img src="docs/demo.gif" alt="작업 표시줄 위의 휠로 볼륨을 올리고 내리면 그 위에 작은 막대가 나오고, 막대를 드래그해 볼륨을 정하고 스피커를 클릭해 음소거를 켜고 끕니다. 설정에서 모양을 세로 막대와 숫자로 바꿉니다" width="640" />
</p>

커서를 작업 표시줄 위(어느 모니터든)에 두고 휠을 굴리면 시스템 볼륨이 오르내립니다.
다른 곳에서 굴린 휠은 건드리지 않습니다.

| 시스템 | 설치할 것 | 휠이 먹는 곳 |
| --- | --- | --- |
| Windows 10, 11 (x86-64) | `volumemouse-rs.exe` | 작업 표시줄 |
| GNOME 50 또는 51 을 쓰는 Linux | GNOME Shell 확장 | 위쪽 막대 |
| KDE Plasma, XFCE, Cinnamon, MATE 등을 쓰는 Linux (x86-64) | `volumemouse-rs` | X11 은 패널, Wayland 는 프로그램의 아이콘 |
| macOS 15 이상 | `volumemouse-rs.app` | 메뉴 막대 |

## 작고 가볍습니다

- Windows 에서는 약 8 MB 짜리 `volumemouse-rs.exe` 하나이고, 그 대부분은 설정 창입니다.
  설치할 것도, 따로 깔 런타임도 없습니다. Windows 에 기본으로 들어 있는 DLL 만 씁니다.
- 설정 창은 따로 뜨는 프로세스라 창을 닫으면 끝납니다. 닫혀 있을 때는 메모리를 쓰지 않습니다.
- Windows 에서는 [업데이트](#업데이트)할 때 말고는 파일을 만들지 않습니다. 설정은 레지스트리 값으로 저장합니다.

## 훅으로 다른 프로그램을 늦추지 않습니다

이런 도구는 흔히 실행되는 내내 저수준 마우스 훅(`WH_MOUSE_LL`)을 걸어 둡니다. 그러면 Windows 는
모든 프로그램의 마우스 이벤트마다 그 훅을 부르고 끝나기를 기다립니다. 그래서 커서 이동, 클릭,
`SendInput` 호출 하나하나가 그만큼 느려집니다. 원격 제어나 KVM 소프트웨어처럼 커서를 자주 옮기거나
입력을 자주 넣는 프로그램은 눈에 띄게 느려집니다.

volumemouse-rs 는 대신 Raw Input(`RIDEV_INPUTSINK` 를 준 `RegisterRawInputDevices`)으로
마우스를 읽습니다. Windows 는 이벤트의 사본을 volumemouse-rs 에 보내 두기만 하고 기다리지 않습니다.
휠 이벤트가 오면 커서 아래 창을 보고, 그것이 작업 표시줄이면 Core Audio 로 기본 출력 장치의
마스터 볼륨을 바꿉니다.

예외가 하나 있습니다. Windows 11 은 자기 스피커 아이콘 위에서 휠을 굴리면 스스로도 볼륨을 바꿉니다.
그대로 두면 한 칸이 두 번 먹히고 음소거도 풀립니다. 그래서 커서가 그 아이콘 위나 바로 옆에 있는
동안에만 훅을 걸어 그 휠이 Windows 로 가지 않게 하고, 커서가 벗어나면 훅을 풉니다.

DLL 을 주입하지 않고, 스크립트를 실행하지 않고, 다른 프로세스를 바꾸지 않습니다.

## 쓰는 법

### Windows

`volumemouse-rs.exe` 를 실행하면 알림 영역에 스피커 아이콘이 생깁니다. 아이콘을 누르면 메뉴가 나오고,
가운데 버튼으로 누르면 음소거를 켜고 끕니다.

- **버전**: 버전을 보여 줍니다. 누르면 이 페이지를 엽니다
- **업데이트 설치**: 새 버전이 나오면 그 버전과 함께 나타납니다. [업데이트](#업데이트)를 보세요
- **볼륨 단계**: 휠 한 칸에 1, 2(기본), 5, 10 퍼센트
- **바뀐 볼륨 보이기**: 볼륨이 바뀌면 커서 근처에 작은 막대를 잠깐 보여 줍니다. 막대를 클릭하거나
  드래그하면 그 위치의 볼륨이 되고, 스피커를 클릭하면 음소거를 켜고 끕니다. 커서가 위에 있는 동안에는
  사라지지 않고, 그 위에서 휠을 굴려도 조절됩니다
- **음소거 유지**: 기본으로 켜져 있어서, 직접 건 음소거는 볼륨을 올려도 그대로입니다. 끄면 볼륨을 올릴 때
  음소거가 풀립니다. 어느 쪽이든 볼륨이 0 이 되면 음소거가 걸리고, 거기서 올리면 다시 풀립니다
- **출력 장치**: 소리를 낼 장치를 고릅니다
- **설정**: 설정 창을 엽니다
- **로그인 때 시작**: `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` 에
  프로그램을 넣거나 뺍니다
- **끝내기**

### 설정 창

- **일반**: 볼륨 단계를 1 에서 20 퍼센트 사이로 정하고, volumemouse-rs 가 넘기지 않을 최대 볼륨을 정합니다.
  언어와, 설정 창과 볼륨 창에 함께 쓰는 밝은 테마나 어두운 테마도 고릅니다. 테마는 처음에 시스템을 따릅니다
- **볼륨 창**: 가로 막대, 세로 막대, 숫자만, 끔 중에서 고르고 위치, 크기, 표시 시간, 막대 색을 정합니다.
  배경은 테마 색을 쓰거나 원하는 색으로 바꾸고, 불투명도는 20 에서 100 퍼센트 사이로 정합니다. 배경만
  투명해지고 숫자, 스피커, 막대는 또렷하게 남습니다. 바꾼 모습은 미리보기에 바로 나옵니다
- **단축키**: 볼륨 올리기, 볼륨 내리기, 음소거, 마이크 음소거, 다음 출력 장치. 처음에는 아무것도 정해져
  있지 않습니다. 칸을 누르고 Ctrl, Alt, Win 중 하나 이상과 키 하나를 함께 누르면 정해집니다
  (예: Ctrl+Alt+Up). Shift 는 더할 수 있지만 Shift 만으로는 안 됩니다. F 키만 혼자서나 Shift 하고만
  눌러도 됩니다. 다른 프로그램이 쓰는 단축키는 빨갛게 표시되고, 그 프로그램이 놓으면 몇 초 안에 동작합니다.
  F12 만 누르는 것은 Windows 가 디버거용으로 잡아 두어 쓸 수 없지만, Ctrl, Alt, Shift 와 함께면 됩니다
- **업데이트**: 버전을 보여 주고, 새 버전을 지금 확인하는 버튼이 있습니다. 자동으로 확인할지와 그 간격도 정합니다

바꾸면 바로 적용됩니다. Windows 에서는 설정을 `HKCU\Software\volumemouse-rs` 에 저장합니다.
화면 글자는 시스템 언어를 따르고, 일반에서 직접 고를 수도 있습니다. 영어, 한국어, 일본어, 중국어 간체,
중국어 번체, 독일어, 프랑스어, 스페인어가 있습니다.

### 업데이트

volumemouse-rs 는 켜지고 조금 뒤에, 그다음부터는 6시간마다 GitHub 에서 최신 릴리즈를 확인합니다. 간격은
1시간, 12시간, 1일, 1주로 바꿀 수 있습니다. 설정 창도 열릴 때 확인합니다. 새 버전이 있으면 한 번 알리고,
메뉴와 설정 창에 설치 버튼을 보여 줍니다. 누르기 전에는 아무것도 내려받거나 설치하지 않습니다. macOS 에서는
알림 없이 메뉴와 설정 창에만 나옵니다.

업데이트를 누르면 릴리즈에서 이 시스템용 파일을 HTTPS 로 내려받고, SHA-256 이 릴리즈의 `SHA256SUMS` 와 같은지
확인한 뒤 프로그램을 바꾸고 다시 켭니다. 하나라도 실패하면 프로그램은 그대로 두고, 다운로드 페이지를 열 수
있게 합니다. 파일에 서명은 하지 않으므로, GitHub 의 릴리즈 자체가 바꿔치기된 경우는 막지 못합니다.

volumemouse-rs 가 인터넷에 접속하는 것은 이때뿐이고, 버전이 적힌 요청 말고는 아무것도 보내지 않습니다. 끄려면
설정의 업데이트에서 **자동으로 확인** 을 끄세요. 그러면 **지금 확인** 이나 업데이트를 누를 때만 접속합니다.

- 0.2.0 과 그 전 버전은 업데이트를 확인하지 않습니다. 새 버전을 한 번 직접 내려받으세요.
- GNOME 확장은 새 버전을 알리고 다운로드 페이지를 열기만 합니다. 설치는 아래처럼 직접 합니다. 설정에
  **지금 확인** 도 있습니다.
- 프로그램이 있는 폴더에 쓸 수 있어야 합니다. macOS 에서는 `volumemouse-rs.app` 으로 실행 중이어야 합니다.

### GNOME

GNOME 에서는 일반 프로그램이 위쪽 막대 위의 휠을 받거나 볼륨 창의 자리를 정할 수 없습니다. 그래서
단독 프로그램이 아니라 GNOME 화면 안에서 도는 확장으로 제공합니다.

```sh
gnome-extensions install --force volumemouse@jollaman999.github.io.shell-extension.zip
```

로그아웃했다가 다시 로그인한 뒤 켭니다.

```sh
gnome-extensions enable volumemouse@jollaman999.github.io
```

위쪽 막대에 생기는 스피커 아이콘에 같은 메뉴와 설정이 있습니다. 다만 **로그인 때 시작** 과 **끝내기** 는
없고, 확장을 켜고 끄는 것으로 대신합니다. 켜 두면 로그인할 때 같이 시작합니다.

### 다른 Linux 데스크톱

```sh
tar xf volumemouse-rs-linux-x86_64.tar.gz
cd volumemouse-rs-linux-x86_64
install -Dm755 volumemouse-rs ~/.local/bin/volumemouse-rs
install -Dm644 volumemouse-rs.desktop -t ~/.local/share/applications
install -Dm644 volumemouse-rs.png -t ~/.local/share/icons/hicolor/256x256/apps
```

프로그램 메뉴에서 volumemouse-rs 를 켭니다. glibc 2.31 이상과 PulseAudio 또는 PipeWire 가 필요합니다.
패널에 생기는 스피커 아이콘에 같은 메뉴와 설정이 있습니다. 설정은 `~/.config/volumemouse-rs` 에
저장합니다. GNOME 에서는 확장을 쓰세요.

MATE 와 Cinnamon 에서는 왼쪽 버튼이 설정을, 오른쪽 버튼이 메뉴를 엽니다. Cinnamon 에서 아이콘이 나오려면
`xapp-sn-watcher` 패키지가 있어야 합니다. MATE 에서는 패널에 이렇게 켜 주어야 나옵니다.

```sh
gsettings set org.mate.panel enable-sni-support true
mate-panel --replace &
```

### macOS

`volumemouse-rs-mac.zip` 을 풀어 `volumemouse-rs.app` 을 응용 프로그램 폴더로 옮기고 엽니다.
Apple 의 공증을 받지 않은 앱이라 처음에는 macOS 가 막습니다. 시스템 설정 > 개인정보 보호 및 보안에서
그래도 열기를 누르고 관리자 암호를 넣으세요.

메뉴 막대에 생기는 스피커 아이콘에 같은 메뉴와 설정이 있습니다. 앱은 권한을 요구하지 않습니다.
설정은 앱의 환경설정에 저장합니다.

## 한계

Windows:

- 커서가 Windows 의 스피커 아이콘에 막 올라간 순간(약 0.5 밀리초 안)에 굴린 한 칸은 Windows 로도 갑니다.
  그 한 칸은 볼륨을 2 퍼센트 바꾸고 음소거를 풉니다.
- 관리자 권한으로 실행된 프로그램(작업 관리자 등)의 창이 앞에 있는 동안에는, Windows 가 관리자
  권한이 아닌 프로그램에 마우스 입력을 보내지 않으므로 다른 창이 앞에 올 때까지 아무 일도 일어나지
  않습니다.
- Windows 에는 출력 장치를 바꾸는 공개된 방법이 없습니다. volumemouse-rs 는 Windows 설정이 쓰는
  인터페이스를 쓰는데, Windows 업데이트로 바뀔 수 있습니다.

다른 Linux 데스크톱:

- X11 에서는 패널 위의 휠이 패널에 가지 않습니다. 그래서 거기서 휠로 작업 공간이나 창을 바꿀 수 없습니다.
- Wayland 에서는 프로그램이 패널 위의 휠을 볼 수 없습니다. volumemouse-rs 의 아이콘 위에서만 먹습니다.
- Wayland 의 단축키는 KDE Plasma 처럼 프로그램에 단축키를 주는 데스크톱에서만 되고, 데스크톱이 확인을
  요청합니다.

GNOME:

- GNOME 이 볼륨 키를 늦게 처리하면 그 사이에 굴린 한 칸이 사라질 수 있습니다.

## 백신

Microsoft Defender 같은 백신이 `volumemouse-rs.exe` 를 트로이목마로 잡아 지울 수 있습니다.
오탐입니다. 이 프로그램은 아무것도 주입하지 않고, 스크립트를 실행하지 않고, 마우스 훅은 Windows 의
스피커 아이콘에서만 겁니다([이유](#훅으로-다른-프로그램을-늦추지-않습니다)). 소스는 이 repo 에 있고,
릴리즈마다 파일의 SHA-256 을 `SHA256SUMS` 에 적어 둡니다. 계속 쓰려면 Windows 보안 > 바이러스 및 위협
방지 > 보호 기록에서 그 항목을 골라 작업 > 장치에서 허용을 누르거나, 직접 빌드해서 쓰세요.

## 빌드

Windows 프로그램은 Linux 에서 Rust 와 mingw-w64 툴체인이 든 컨테이너로 교차 빌드합니다.

```sh
make image     # 처음 한 번. 컨테이너 이미지
make windows   # dist/volumemouse-rs.exe
make linux     # dist/volumemouse-rs-linux-x86_64.tar.gz 와 업데이트용 실행 파일
make test      # 단위 테스트
make -C gnome all   # GNOME 확장의 시험과 압축 파일. gjs, glib-compile-schemas, zip 필요
make sums      # dist/SHA256SUMS. 릴리즈할 파일이 모두 dist 에 있어야 함
make lock      # Cargo.lock 갱신
```

`IMAGE` 로 다른 컨테이너 이미지를 쓸 수 있습니다(`make windows IMAGE=...`). 빌드는 아이콘, 매니페스트,
버전 정보를 넣으려고 `x86_64-w64-mingw32-windres`(또는 `WINDRES`)를 실행합니다.

## 라이선스

Apache License 2.0. [LICENSE](LICENSE) 를 보세요.
