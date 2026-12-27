# AI 제공자 구조

**설계 단계다. 아직 구현된 것은 없다.**

## 두 갈래

```
역할 + 작업 계약
      │
      ▼
 AgentRuntime  : 도구를 쓰며 스스로 일하는 AI       ImageProvider / SoundProvider : 하나를 만들어 주는 API
   ├ Claude Code (설치된 CLI)   ← 먼저               ├ 무료 방식: AI가 찍은 도트, 코드로 만든 효과  ← 먼저
   ├ Codex (설치된 CLI)         ← 그다음             ├ OpenAI, Gemini 등
   └ API 직접: Anthropic, OpenAI, Gemini            └ 이 컴퓨터의 모델
```

사용자가 정한 순서다 ([ADR 0003](ADR/0003-installed-cli-first.md), [ADR 0004](ADR/0004-free-graphics-first.md)).

## 실행기가 할 일

```rust
trait AgentRuntime {
    fn available(&self) -> Result<(), String>;        // 설치, 로그인
    fn start(&self, task: &Task, role: &Role) -> Run; // 사건을 흘려 보낸다: 말, 도구, 비용, 끝
}
```

실행기는 역할 글, 작업 계약, 허락한 도구를 자기 형식으로 바꿔 넘기고 사건을 같은 꼴로 돌려준다. 순서, 파일 범위, 완료 확인은 조율자가 하므로 실행기가 바뀌어도 달라지지 않는다.

Claude Code는 `claude -p`에 `--output-format stream-json`, `--allowedTools`, `--mcp-config`, `--append-system-prompt`, `--model`로 부른다. 새 프로젝트에서 `moru` 안내를 읽는 것과 `moru accept`가 권한 설정에 막히는 것은 실제 세션(haiku)에서 한 번 확인했다. stream-json을 받아 처리하는 것은 아직 해 보지 않았다.

## 배포하기 전에 풀어야 할 것

Anthropic 문서는 외부 개발자가 자기 제품에 claude.ai 로그인을 넣거나, 구독 자격으로 사용자를 대신해 요청을 보내는 것을 허용하지 않고, API 키를 쓰라고 한다. 사용자가 고치지 않은 Claude Code에 자기 구독으로 로그인하는 것은 막지 않는다고 하지만, **다른 프로그램이 그 CLI를 대신 부리는 경우는 분명히 적혀 있지 않다.**

- 자기 컴퓨터에서 자기가 쓰는 동안: 설치된 CLI로 시작한다. Moru는 로그인 정보를 읽거나 저장하지 않는다.
- **다른 사람에게 배포하기 전에**: Anthropic에 확인하거나, 사용자의 API 키를 쓰는 실행기를 기본으로 한다. 이것이 풀리기 전에는 Studio를 배포판으로 내지 않는다.

출처: [Legal and compliance](https://code.claude.com/docs/en/legal-and-compliance), [Agent SDK overview](https://code.claude.com/docs/en/agent-sdk/overview) (2026-12-27 확인). Codex의 조건은 아직 확인하지 않았다.

## 모델 고르기

`%APPDATA%\moru\config.json`에 역할마다 적는다. 프로젝트에는 넣지 않는다.

```json
{ "roles": { "designer": { "runtime": "claude", "model": "opus" }, "qa": { "runtime": "claude", "model": "haiku" } } }
```

## 키와 돈

- API 키는 Windows 자격 증명 관리자에 둔다(`keyring` 크레이트, MIT/Apache-2.0). 프로젝트, 로그, 명령줄 인자에 적지 않는다.
- 돈이 드는 요청은 개수와 예상 금액을 보이고 승인을 받는다. 한 번의 승인을 다음 요청에 이어 쓰지 않는다.

## MCP

외부 AI 도구에게는 MCP(stdio)로 도구 목록을 연다. 안에서는 함수를 바로 부른다. MCP는 문 하나일 뿐 내부 통신 방식이 아니다 ([ADR 0008](ADR/0008-library-and-small-mcp.md)).
