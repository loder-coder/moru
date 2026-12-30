# 0036 실행기는 지시만 받고, Claude Code는 좁혀서 켠다

2026-12-30 · 지시와 직접 돌려 본 것에 근거한 기술 판단

## 상황

[설계](../PROVIDER_ARCHITECTURE.md)의 `start(&Task, &Role)`는 실행기에게 작업과 역할을 통째로 준다. 그러면 실행기가 작업의 뜻을 알게 되고, 실행기마다 권한을 스스로 셈하게 된다.

## 결정

- 실행기가 받는 것은 `Order` 하나다: 폴더, 규칙 글, 할 일 글, 켤 도구, 쓸 수 있는 자리, 보고의 꼴, 모델, 비용. 작업의 번호도 역할도 없다. 내는 것은 사건의 흐름과 멈추는 손잡이다.
- 순서, 권한, 견주기, 확인, 다시 하기는 조율자가 한다. 조율자의 시험은 모두 **가짜 실행기**로 한다.
- Claude Code는 사용자가 설치하고 로그인한 `claude`를 `-p`로 켠다. 할 일은 표준 입력으로 준다(명령줄은 다른 프로그램이 볼 수 있다). 켤 때의 인자는 이렇다:
  - `--restricted --strict-mcp-config --disable-slash-commands --no-chrome --no-session-persistence`: 사용자의 설정, 훅, 다른 MCP 서버가 섞이지 않는다.
  - `--tools`: 파일 도구 다섯(`Read Glob Grep Edit Write`)이거나 없음. **셸과 웹은 켜지 않는다.**
  - `--permission-mode dontAsk --permission-prompts none --allowedTools --disallowedTools`: 허락한 자리에만 쓰고, 묻지 않고 거절한다.
  - `--json-schema`: 보고의 꼴. `--max-budget-usd`: 쓴 만큼 돈이 나가는 로그인일 때의 한도.
- 켜진 뒤 첫 줄(`init`)에서 **실제로 켜진 도구와 권한 방식**을 보고, 청한 것과 다르면 일을 시키지 않고 끈다.
- moru의 도구는 `moru mcp <폴더> --only … --writes …`로 준다. 목록에 없는 도구는 보이지도 불리지도 않고, 그림과 기록도 허락한 자리에만 적힌다. Studio의 실행 파일도 같은 서버가 된다.
- 프로세스는 Windows의 작업 개체(Job Object)에 넣는다. 멈추면 딸린 것까지 꺼지고, 조율자가 갑자기 꺼져도 함께 꺼진다.
- 로그인은 `claude auth status --json`에 묻고 `loggedIn`과 `authMethod` 두 칸만 본다. 키와 로그인 파일은 열지 않는다. 계정의 것이 실린 줄(`rate_limit_event` 등)은 **종류만** 세고 적지 않는다.
- **맡기는 것은 허락이다.** 파일을 쓸 힘을 주는 일이므로 Studio에서는 승인과 같은 Windows의 확인 창을 지나고([0032](0032-approval-through-a-native-window.md)), 터미널에서는 사람이 `moru work`를 부른다. MCP에는 맡기는 도구가 없다.
- 모르는 줄은 건너뛰고 종류를 한 번 남긴다. 새 판이 줄을 더해도 멈추지 않는다.

## 다른 길

- Agent SDK: Python이나 Node가 따로 있어야 하고, 배포 조건의 물음은 그대로다.
- `--dangerously-skip-permissions`와 격리: 격리가 없으므로 쓸 수 없다.
- `--bare`: 구독 로그인으로는 쓸 수 없다.
- 셸을 `moru`만 허락해서 주기: 규칙이 글자를 맞추는 것이라 돌아갈 길이 많다.

## 따라오는 것

- 꼴은 2.1.358을 직접 돌려 받은 것(`tests/claude/`)에 맞추었다. 판이 바뀌면 다시 받아야 한다.
- npm으로 설치한 `claude.cmd`는 쓰지 못한다. 배치 파일에는 인자를 안전하게 넘길 수 없다.
- 켜고 나서 작업 개체에 넣기까지 아주 짧은 틈이 있다. 그 사이에 스스로 다른 프로그램을 켜면 묶이지 않는다. 셸이 없으므로 AI가 할 수 있는 일은 아니다.
