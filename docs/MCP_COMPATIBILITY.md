# MCP 호환성

`moru mcp 폴더`가 여는 stdio 서버가 규격을 어디까지 따르고, 무엇으로 확인했는지 적는다. 코드는 [`src/mcp.rs`](../src/mcp.rs), 시험은 [`tests/mcp.rs`](../tests/mcp.rs)와 [`tests/clients/`](../tests/clients)에 있다.

## 지원하는 판

| 판 | 여는 법 | 상태 |
|---|---|---|
| 2026-07-28 | `initialize` 없음. 요청마다 `_meta`에 판과 클라이언트 능력. `server/discover` | 구현·테스트 완료 |
| 2025-11-25, 2025-06-18, 2024-11-05 | `initialize` | 구현·테스트 완료 |
| 2025-03-26 | `initialize`. **이 판에서만** 묶음(batch) 요청 | 구현·테스트 완료 |

모르는 판을 부르면 `-32022`와 지원 목록을 준다. `initialize`에서 모르는 판을 말하면 규격대로 우리가 아는 가장 새 `initialize` 판을 답한다.

제공하는 것은 **도구뿐**이다. resources, prompts, sampling, 진행 알림, HTTP 전송은 미구현이고 능력 목록에도 없다. 필요해지기 전에는 만들지 않는다.

## 오류

| 상황 | 답 |
|---|---|
| JSON이 아님 | `-32700` |
| 요청의 꼴이 틀림 (`jsonrpc` 없음, `id`가 null이거나 소수, 새 판인데 `_meta` 없음) | `-32600` / `-32602` |
| 모르는 메서드, 그 판에 없는 메서드 | `-32601` |
| 모르는 도구, 틀린 `cursor` | `-32602` |
| 도구는 있는데 인자가 틀림, 게임 쪽의 실패 | 정상 답에 `isError: true`와 **AI가 고칠 수 있는 말** (어느 인자가 왜, 있는 인자는 무엇인지) |

알림에는 답하지 않는다. `notifications/cancelled`로 취소한 요청은 차례가 되어도 답하지 않는다. 이미 돌고 있는 것은 끝까지 돌고 답만 버린다.

## 도구의 입력

모든 도구가 `inputSchema`를 갖고, **서버가 그 스키마를 스스로 지킨다**: 필수, 종류, 범위, 길이, 고를 수 있는 값, 모르는 인자. 스키마와 검사가 표 하나(`TOOLS`)에서 나오므로 둘이 어긋날 수 없다. 시험은 모든 도구의 모든 인자에 틀린 값을 넣어 본다.

크기의 상한: 글 답 40,000자(큰 상태는 이름과 크기만 알려 주고 `look`으로 고르게 한다), 한 번에 36,000틱, 한 게임에 1,000,000틱, 함께 켜 두는 게임 넷.

## `game_shot`

- `image` 내용에 `image/png`, base64. 앞에 배율과 틱을 적은 글이 온다.
- 도트가 보이게 정수 배로 키우되 긴 쪽이 1,568점을 넘지 않는다. 넘으면 AI 쪽에서 줄여 도트가 뭉개진다.
- 시험은 base64를 풀고 PNG를 읽어, 크기와 점의 색이 화면과 같은지 본다.

## 무엇으로 확인했나

| 클라이언트 | 하는 일 | 어디서 |
|---|---|---|
| `tests/mcp.rs` (10개) | 진짜 프로세스와 파이프로 켜기부터 기록까지, 깨진 메시지, 판 고르기, 스키마, 그림, 취소, 플레이 보존, 관찰, 판단의 분리 | CI |
| 공식 Python SDK 2.4.1 | 새 판과 옛 판으로 전체 과정 | CI |
| 공식 TypeScript SDK 1.32.3 | 옛 판으로 전체 과정 | CI |
| 공식 JSON 스키마 (판 다섯) | 주고받은 메시지를 모두 대조 | CI |
| 진짜 Claude Code | 화면에만 있는 숫자를 읽고, 목표에 닿아 기록을 남김. 기록은 따로 다시 돌려 확인 | **이 컴퓨터에서만.** 로그인과 사용량이 필요하다 |

```
cargo test --test mcp
python tests/clients/official.py target/release/moru.exe
node official.mjs target/release/moru.exe            # SDK를 설치한 폴더에서
python tests/clients/claude.py target/release/moru.exe
```

결과는 [현재 상태 평가](CURRENT_STATE_AUDIT.md)에 날짜와 함께 있다. CI는 main 푸시와 Pull Request마다 돌고, GitHub에서 도는 것은 아직 확인하지 않았다.

## 하지 않은 것

- Codex CLI, Claude Desktop, 다른 MCP 클라이언트로는 해 보지 않았다.
- 요청은 하나씩 처리한다. 긴 `check`가 도는 동안 다른 요청은 기다린다.
