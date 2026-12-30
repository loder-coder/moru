# AI 제공자 구조

**있는 것은 Claude Code 실행기 하나와 시험용 가짜 실행기다**(단위 7). Codex, API를 직접 부르는 실행기, 그림과 소리의 제공자는 아직 없다.

## 두 갈래

```
역할 + 작업 계약
      │
      ▼
 AgentRuntime  : 도구를 쓰며 스스로 일하는 AI       ImageProvider / SoundProvider : 하나를 만들어 주는 API (없음)
   ├ Claude Code (설치된 CLI)   ✔                   ├ 무료 방식: AI가 찍은 도트, 코드로 만든 효과  ← 먼저
   ├ Codex (설치된 CLI)         ← 단위 8            ├ OpenAI, Gemini 등
   └ API 직접: Anthropic, OpenAI, Gemini            └ 이 컴퓨터의 모델
```

사용자가 정한 순서다 ([ADR 0003](ADR/0003-installed-cli-first.md), [ADR 0004](ADR/0004-free-graphics-first.md)).

## 실행기가 할 일

```rust
trait AgentRuntime: Send + Sync {
    fn available(&self) -> Result<Ready, String>;      // 이름, 판, 쓴 만큼 돈이 나가는 로그인인가
    fn start(&self, order: &Order) -> Result<Run, String>;  // 사건의 흐름과 멈추는 손잡이
}
```

`Order`에는 폴더, 규칙 글, 할 일 글, 켤 도구, 쓸 수 있는 자리, 보고의 꼴, 모델, 비용의 한도가 있다. 작업의 번호도 역할의 이름도 없다. 실행기는 이것을 자기 형식으로 바꾸어 켜고, 일어나는 일을 `started` `text` `tool_call` `tool_result` `usage` `warning` `error` `completed`로 옮긴다. 순서, 권한, 바뀐 파일, 완료 확인은 조율자가 하므로 실행기가 바뀌어도 달라지지 않는다 ([ADR 0036](ADR/0036-runtime-gets-an-order.md)).

코드: [`runtime.rs`](../src/work/runtime.rs)(꼴), [`pipe.rs`](../src/work/pipe.rs)(프로세스와 줄), [`claude.rs`](../src/work/claude.rs), [`fake.rs`](../src/work/fake.rs).

## Claude Code

사용자가 설치하고 로그인한 `claude`(Windows에서는 `claude.exe`)를 화면 없이 켠다. 켜는 인자와 까닭은 [ADR 0036](ADR/0036-runtime-gets-an-order.md)에 있다.

- 로그인되어 있는지는 `claude auth status --json`에 묻고 두 칸만 본다. **키도 로그인 파일도 열지 않는다.** 쓴 만큼 돈이 나가는 로그인이면 작업의 `cost_usd`가 0보다 커야 시작하고, 그 값을 CLI에도 한도로 준다.
- 켜진 첫 줄에서 청하지 않은 도구나 다른 권한 방식을 보면 일을 시키지 않고 끈다.
- stream-json을 줄마다 읽는다. 모르는 줄은 건너뛰고 종류만 한 번 적는다. 한 줄이 32MB를 넘으면 멈춘다.
- 보고는 `--json-schema`로 받는다. 보고 없이 끝나면 실패다.
- 멈추면 딸린 프로그램까지 모두 꺼진다. 조율자가 갑자기 꺼져도 함께 꺼진다(직접 해 보았다).

꼴은 **2.1.358**을 직접 돌려 받은 것에 맞추었다([`tests/claude/`](../tests/claude)). 자동 시험은 이 기록과 흉내 내는 프로그램으로 하고 돈도 로그인도 쓰지 않는다. 진짜로 돌린 결과는 [현재 상태 평가](CURRENT_STATE_AUDIT.md#진짜-claude-code로)에 있다.

안 되는 것: npm으로 설치한 `claude.cmd`, 구독의 한도를 넘긴 뒤 추가 사용이 켜져 있는지 아는 것. Windows 밖에서는 돌려 보지 않았다.

## 배포하기 전에 풀어야 할 것

Anthropic 문서는 외부 개발자가 자기 제품에 claude.ai 로그인을 넣거나, 구독 자격으로 사용자를 대신해 요청을 보내는 것을 허용하지 않고, API 키를 쓰라고 한다. 사용자가 고치지 않은 Claude Code에 자기 구독으로 로그인하는 것은 막지 않는다고 하지만, **다른 프로그램이 그 CLI를 대신 부리는 경우는 분명히 적혀 있지 않다.**

- 자기 컴퓨터에서 자기가 쓰는 동안: 설치된 CLI로 시작한다. Moru는 로그인 정보를 읽거나 저장하지 않는다.
- **다른 사람에게 배포하기 전에**: Anthropic에 확인하거나, 사용자의 API 키를 쓰는 실행기를 기본으로 한다. 이것이 풀리기 전에는 Studio를 배포판으로 내지 않는다.

출처: [Legal and compliance](https://code.claude.com/docs/en/legal-and-compliance), [Agent SDK overview](https://code.claude.com/docs/en/agent-sdk/overview) (2026-12-27 확인). Codex의 조건은 아직 확인하지 않았다.

## 모델 고르기

지금은 `moru work --model <이름>`이고, 적지 않으면 Claude Code의 기본이다. Studio에는 고르는 곳이 없다. 역할마다 다른 모델을 `%APPDATA%\moru\config.json`에 적어 두는 것은 **아직 없다.** 만들 때도 프로젝트에는 넣지 않는다.

## 키와 돈

아직 없는 것이고, 만들 때 이렇게 한다.

- API 키는 Windows 자격 증명 관리자에 둔다(`keyring` 크레이트, MIT/Apache-2.0). 프로젝트, 로그, 명령줄 인자에 적지 않는다.
- 돈이 드는 요청은 개수와 예상 금액을 보이고 승인을 받는다. 한 번의 승인을 다음 요청에 이어 쓰지 않는다.

## MCP

외부 AI 도구에게는 MCP(stdio)로 도구 목록을 연다. 조율자가 맡긴 AI도 같은 서버를 쓰되, 계약에 있는 도구와 자리만 보인다(`--only` `--writes`). 안에서는 함수를 바로 부른다. MCP는 문 하나일 뿐 내부 통신 방식이 아니다 ([ADR 0008](ADR/0008-library-and-small-mcp.md)).
