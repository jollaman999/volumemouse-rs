<h1 align="center">volumemouse-rs</h1>

<p align="center">전역 마우스 훅 없이, Windows 작업표시줄 위에서 마우스 휠로 볼륨을 조절합니다.</p>

<p align="center"><a href="README.md">English</a> | 한국어 | <a href="README.ja.md">日本語</a> | <a href="README.zh-CN.md">简体中文</a></p>

<p align="center">
  <img src="docs/demo.gif" alt="그림: 창 위에서 굴린 휠은 창을 스크롤하고, 작업표시줄 위에서 굴린 휠은 볼륨을 58 퍼센트까지 올렸다가 50 으로 내리며 작업표시줄 위 작은 막대에 보여 줍니다" width="720" />
</p>

커서를 작업표시줄 위(어느 모니터든)에 두고 휠을 굴리면 시스템 볼륨이 오르내립니다.
다른 곳에서 굴린 휠은 건드리지 않습니다.

## 작고 가볍습니다

- 약 320 KB 짜리 `volumemouse-rs.exe` 하나입니다. 설치할 것도, 따로 깔 런타임도 없습니다.
  Windows 에 기본으로 들어 있는 DLL 만 씁니다.
- 폴링하지 않습니다. 아무 일이 없을 때는 타이머도 돌지 않습니다. 마우스 입력과 메뉴를 기다릴
  뿐이고, 다른 프로그램의 입력 경로에는 아무것도 끼워 넣지 않습니다.
- 파일을 만들지 않습니다. 설정은 레지스트리 값으로 저장합니다.

## 왜 훅을 쓰지 않나

이런 도구는 흔히 저수준 마우스 훅(`WH_MOUSE_LL`)을 겁니다. 그러면 Windows 는 모든 프로그램의
마우스 이벤트마다 그 훅을 부르고 끝나기를 기다립니다. 그래서 커서 이동, 클릭, `SendInput`
호출 하나하나가 그만큼 느려집니다. 원격 제어나 KVM 소프트웨어처럼 커서를 자주 옮기거나 입력을
자주 넣는 프로그램은 눈에 띄게 느려집니다.

volumemouse-rs 는 대신 Raw Input(`RIDEV_INPUTSINK` 를 준 `RegisterRawInputDevices`)으로
마우스를 읽습니다. Windows 는 이벤트의 사본을 volumemouse-rs 에 보내 두기만 하고 기다리지 않습니다.
휠 이벤트가 오면 커서 아래 창(`WindowFromPoint`)을 보고, 그것이 작업표시줄(`Shell_TrayWnd`
또는 `Shell_SecondaryTrayWnd`)이면 Core Audio(`IAudioEndpointVolume`)로 기본 출력 장치의
마스터 볼륨을 바꿉니다.

훅을 걸지 않고, DLL 을 주입하지 않고, 스크립트를 실행하지 않고, 다른 프로세스를 바꾸지 않습니다.

## 쓰는 법

`volumemouse-rs.exe` 를 실행하면 알림 영역에 스피커 아이콘이 생깁니다. 아이콘을 누르면 메뉴가 나옵니다.

- **버전**: 버전을 보여 줍니다. 누르면 이 페이지를 엽니다
- **볼륨 단계**: 휠 한 칸에 1, 2(기본), 5, 10 퍼센트
- **바뀐 볼륨 보이기**: 볼륨이 바뀌면 커서 근처에 작은 막대를 잠깐 보여 줍니다.
  휠을 계속 굴리는 동안에는 그 자리에 머뭅니다
- **로그인 때 시작**: `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` 에
  프로그램을 넣거나 뺍니다
- **끝내기**

볼륨 키처럼, 휠을 올리면 음소거가 풀립니다. 설정은 `HKCU\Software\volumemouse-rs` 에
저장합니다. 메뉴는 Windows 표시 언어를 따라 영어, 한국어, 일본어, 简体中文(번체 중국어
Windows 에서도) 중 하나로 나오고, 그 밖의 언어에서는 영어로 나옵니다.

## 한계

- Raw Input 은 휠을 삼키지 못하므로 작업표시줄도 휠을 그대로 받습니다. 작업표시줄이 스스로
  휠에 반응하는 자리에서는 둘 다 일어납니다.
- 관리자 권한으로 실행된 프로그램(작업 관리자 등)의 창이 앞에 있는 동안에는, Windows 가 관리자
  권한이 아닌 프로그램에 마우스 입력을 보내지 않으므로 다른 창이 앞에 올 때까지 아무 일도 일어나지
  않습니다.

## 백신

Microsoft Defender 같은 백신이 `volumemouse-rs.exe` 를 트로이목마로 잡아 지울 수 있습니다.
오탐입니다. 이 프로그램은 훅을 걸지 않고, 아무것도 주입하지 않고, 스크립트를 실행하지 않습니다.
소스는 이 repo 에 있고, 릴리즈마다 파일의 SHA-256 을 `SHA256SUMS` 에 적어 둡니다. 계속 쓰려면
Windows 보안 > 바이러스 및 위협 방지 > 보호 기록에서 그 항목을 골라 작업 > 장치에서 허용을
누르거나, 직접 빌드해서 쓰세요.

## 빌드

Windows 프로그램은 Linux 에서 Rust 와 mingw-w64 툴체인이 든 컨테이너로 교차 빌드합니다.

```sh
make windows   # dist/volumemouse-rs.exe
make test      # 단위 테스트
make lock      # Cargo.lock 갱신
make demo-gif  # docs/demo.gif 그리기 (Python, Pillow)
```

`IMAGE` 로 컨테이너 이미지를 지정합니다(`make windows IMAGE=...`). 빌드는 아이콘, 매니페스트,
버전 정보를 넣으려고 `x86_64-w64-mingw32-windres`(또는 `WINDRES`)를 실행합니다.

## 라이선스

Apache License 2.0. [LICENSE](LICENSE) 를 보세요.
