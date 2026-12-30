# 작업 계약

AI에게 일을 맡기는 방법이다. 단위 7에서 만들었다. 코드는 [`src/work/`](../src/work), 시험은 [`tests/work.rs`](../tests/work.rs)(가짜 실행기)와 [`tests/runtime.rs`](../tests/runtime.rs)(진짜 Claude Code의 기록)에 있다. 모든 역할과 모든 AI 도구가 같은 꼴을 쓴다.

계약은 둘이다. **에이전트 정의**는 "누가 무엇을 할 수 있는가"이고 바뀌지 않는다. **작업**은 "이번에 무엇을 하는가"이고 매번 생긴다. 모르는 칸이 있으면 오류다: 잘못 적은 권한이 조용히 무시되지 않게 한다.

```
.moru/
├── policy.json                    이 프로젝트에서 누구에게도 넘지 않게 할 것 (없으면 기본)
├── agents/<id>/agent.json         정의
│              prompt.md           역할의 지침
├── tasks/<번호>/task.json          작업 (사람이 적는다)
│               said.json          물어본 것의 답과 덧붙인 말 (사람이 적는다)
│               state.json         시도마다 어떻게 끝났는가 (조율자가 적는다)
│               result.json        마지막 결과와 증거 (조율자가 적는다)
└── runs/<번호>-<몇 번째>/           시도의 기록. 이 컴퓨터에만 있고 git에 넣지 않는다
```

## 에이전트 정의 (`agent.json` + `prompt.md`)

`moru new`로 만든 프로젝트에 견본(`example-sprite`)이 들어 있다.

```json
{
  "id": "pixel-artist",
  "role": "캐릭터와 타일의 도트 그림을 그린다",
  "needs":   [ { "kind": "art-bible", "approved": true }, { "kind": "palette", "approved": true } ],
  "context": [ "@task", "@needs", "@failure" ],
  "makes":   [ { "kind": "sprite", "at": "art/*.png" } ],
  "tools":   [ "files", "moru:art_import", "moru:art_check", "moru:check" ],
  "writes":  [ "art/*.png", "raw/**" ],
  "done":    [ { "check": "check" }, { "check": "art_clean" }, { "check": "palette", "of": "palette" } ],
  "approve": [ { "kind": "sprite", "when": "first" } ],
  "fail":    { "tries": 3, "minutes": 15, "cost_usd": 0, "then": "ask" }
}
```

| 칸 | 뜻 | 받아들이지 않는 것 |
|---|---|---|
| `id` | 폴더의 이름과 같다. 소문자, 숫자, `-` | 폴더와 다른 이름 |
| `role`, `prompt.md` | 무엇을 하는 이인가. 지침은 규칙 글의 뒤에 붙는다 | 빈 지침 |
| `needs` | 있어야 시작하는 결과물의 종류. `approved`면 사람의 승인까지 | 스스로 만드는 종류(순서를 정할 수 없다) |
| `context` | 할 일 글에 넣을 것. `@task` `@needs` `@failure` | `@task`가 없는 것 |
| `makes` | 만드는 종류와 자리 | 그 종류가 있을 수 없는 자리, `writes` 밖 |
| `tools` | `files`(읽고 쓰기)와 `moru:<MCP 도구>` | 없는 도구. 셸과 웹은 목록에 없다 |
| `writes` | 쓸 수 있는 자리. `*`는 한 단계, `**`는 끝에서만 | `..`, 절대 경로, 아래의 보호하는 자리 |
| `done` | 조율자가 직접 볼 것. 아래의 일곱 | 모르는 확인. 명령을 적는 칸은 없다 |
| `approve` | 사람의 승인을 기다릴 종류. `first`(처음 만들 때)나 `always` | 승인이 없는 종류(`code` 등) |
| `fail` | 한 번 맡길 때의 한도와, 다 쓰면 `ask`(사람에게)나 `skip` | 1~10번, 1~240분, $0~1000 밖 |

종류(`kind`)는 [대장](ARTIFACT_REGISTRY.md)이 아는 열셋이다. 모르는 종류는 오류다. 받아 주면 잘못 적은 이름이 영원히 기다리는 작업이 된다. `src/` 안의 것은 파일이 아니라 **선언마다** 종류가 있다: `system` `start` `tick` `game`은 `code`, `draw`는 `vfx`, `sprite` `map` `sound`(와 `mixer`) `music` `palette`는 그 이름, `anim`은 `animation`, `tiles`는 `tileset`이다. 그래서 화면에 새로 나오는 기능을 짜는 역할은 `code`만 적으면 안 되고 `vfx`도 적어야 한다. 적지 않은 종류를 고치면 그 시도는 실패다.

`done`의 확인은 `check`(`moru check` 전체), `goal`, `replay`(기록 다시 돌리기), `art_clean`, `palette`, `size`, `exists`뿐이다. **새 에이전트는 파일만 더하면 되지만, 새로운 종류의 확인은 코드다.** 이것이 이 설계의 한계다.

## 작업 (`task.json`)

```json
{
  "id": 12,
  "role": "pixel-artist",
  "goal": "떨어지는 동전 그림",
  "reads": ["art/hero.png"],
  "writes": ["art/coin.png"],
  "after": [7],
  "done": [ { "check": "size", "of": "art/coin.png", "width": 16, "height": 16 } ],
  "approve": "sprite",
  "limit": { "tries": 3, "minutes": 15, "cost_usd": 0 }
}
```

- `role`은 정의의 id다. `done`은 정의의 것에 **더해진다.** 줄일 수 없다.
- `approve`를 적으면 처음이 아니어도 기다린다.
- 만드는 것은 사람이다: `moru tasks --agent <id> --goal "…" [--writes …]`나 Studio. 적는 것은 맡기는 것이 아니다. AI에게는 작업을 적는 도구가 없다.

## 지켜지는 규칙

1. **조율자는 역할의 이름을 모른다.** 결과물의 종류만 안다. 시험의 정의는 `zebra`와 `plum`이고, 처음 보는 역할을 더할 때 고치는 코드는 없다.
2. **실행기는 작업의 뜻을 모른다.** 글, 도구, 폴더를 받아 돌리고 사건을 돌려준다 ([ADR 0036](ADR/0036-runtime-gets-an-order.md)).
3. **권한은 좁아지기만 한다.** 실제 권한 = 정의 ∩ 작업 ∩ 정책. 작업이 정의나 정책보다 넓은 것을 바라면 시작 전에 거절한다. 정책이 막은 도구는 빼고 시작하고, 무엇을 뺐는지 말한다.
4. **어떤 정의로도 얻을 수 없는 자리가 있다**: `spec.lock`, `.moru/`, `.git/`, `.claude/`, `.mcp.json`, `CLAUDE.md`, `AGENTS.md`, 키처럼 보이는 파일. 정의에 적으면 그 정의는 쓸 수 없다.
5. **맡길 때 본 계약으로만 한다.** 하는 도중에 정의나 작업이나 정책이 바뀌면 그 작업은 시작하지 않는다.

## 순서와 상태

작업은 `after`에 적은 작업과, 자기 `needs`의 종류를 만드는 작업을 기다린다. 서로 기다리면 아무것도 시작하지 않고 고리를 보인다: `1 → 3 → 2 → 1`.

```
기다림 → 준비됨 → 하는 중 → 확인하는 중 ─┬→ (승인 필요) → 끝남
             ▲                       │        └ 거절, 수정 요청 ┐
             └──── 다시 해야 함 (한도 안) ◄┴─ 실패 ◄──────────────┘ ── 한도 넘음 → 막힘(사람에게) 또는 건너뜀
```

- 상태는 적어 두지 않고 셈한다 ([ADR 0033](ADR/0033-work-lives-in-dot-moru.md)). 승인하면 저절로 끝남이 된다.
- 승인을 기다리는 작업은 **거기에 기대는 작업만** 막는다.
- 한 번에 하나씩 한다. 둘을 나란히 하는 것은 단위 8이다.

## 시도 하나

1. 프로젝트의 모든 파일을 적어 두고, 옛 내용을 남긴다.
2. 규칙 글과 할 일 글을 만들어 실행기에 맡기고, 일어나는 일을 `log.jsonl`에 적는다.
3. 끝나면(다 했든, 멈췄든, 죽었든) 파일을 다시 견준다 ([ADR 0034](ADR/0034-compare-the-files-themselves.md)). 허락한 자리 밖이 바뀌었으면 실패다. 보호하는 자리는 되돌린다.
4. `done`을 조율자가 **직접 다시 돌린다.** AI가 통과했다고 한 것은 보지 않는다. 만들기로 한 종류가 실제로 생기거나 바뀌었는지, 그 결과물이 검수를 통과하는지도 본다.
5. 통과하면 대장에 올리고(만든 이와 작업의 번호가 함께 남는다), 승인이 필요하면 기다린다. 승인을 적는 길은 조율자에 없다.

### 실패

- 다시 할 때는 까닭, 반례, 지난 기록의 끝, 사람이 남긴 말을 `@failure`로 넘긴다.
- **같은 까닭으로 거듭 실패하면 한도가 남아도 멈춘다.** 목표를 찾느라 몇 틱을 보았는지만 다른 것은 같은 까닭으로 친다. 더 가까이 갔거나 증명이 늘었으면 다른 까닭이다.
- 시도의 수, 시간, 비용은 맡길 때마다 새로 센다. 사람이 멈췄거나, AI가 물었거나, 범위를 어겼으면 저절로 다시 하지 않는다.
- `skip`은 이것을 기다리는 작업이 없거나, 필요한 종류가 이미 갖추어져 있을 때만 건너뛴다. 아니면 사람에게 묻는다. 건너뛴 것은 목록과 결과에 남는다.

## 결과와 증거 (`result.json`)

AI는 실행기를 통해 `{ status, files, evidence, guesses, questions }`를 보고한다. `status`는 `done` `failed` `blocked`(답을 듣지 않고는 만들 수 없음)다. `result.json`은 AI가 아니라 조율자가 쓴다.

```json
{
  "task": 1, "agent": "example-sprite", "run": "1-1", "status": "done",
  "files": [ { "how": "made", "path": "src/art-coin.moru" } ],
  "made": [ { "name": "sprite coin", "kind": "sprite", "hash": "sha256:0adb…", "version": 1, "waits": true } ],
  "evidence": [
    { "kind": "judged", "what": "빠른 검수를 돌렸다", "by": "example-sprite", "detail": "다시 돌린 것만 인정하므로 의견으로 내림", "claimed": "ran" },
    { "kind": "proved", "what": "모든 입력에 대한 증명", "ok": true, "by": "moru", "detail": "증명 184/184" }
  ],
  "guesses": [], "questions": [], "seconds": 14.9, "cost_usd": 0.0065
}
```

| kind | 뜻 | 누가 만들 수 있나 |
|---|---|---|
| `proved` | 모든 입력에 대해 증명됨 | 조율자가 돌린 `moru check`만 |
| `ran` | 실제로 돌린 결과 | 조율자 |
| `seen` | 화면이나 그림에서 관찰함 | AI. 이번 시도에서 그 도구를 정말 써서 답을 받았을 때만 |
| `judged` | AI의 의견 | AI |
| `approved` | 사람이 승인함 | 사람만 |

AI가 `proved`나 `ran`이나 `approved`라고 해도 의견(`judged`)으로 내리고, 무엇이라고 주장했는지를 남긴다. 의견만으로는 끝나지 않는다. 다만 바르게 말한 것까지 깎을 수는 있다: 소스를 읽었다는 말은 `seen`이 아니라 의견이다. `files`에 적었는데 바뀌지 않은 파일이 있으면 그것도 드러난다.

`cost_usd`는 실행기가 알려 준 **정가로 친 값**이다. 구독으로 로그인했으면 따로 나간 돈이 아니다.

### 기계가 확인하지 못하는 것

**할 일로 적은 말 자체는 확인하지 않는다.** 확인하는 것은 `done`과 명세의 규칙이다. 진짜로 이런 일이 있었다(2026-12-30): "보스가 있는 동안에는 보통 운석이 나오지 않는다"고 시켰는데, 목표 찾기가 두 번 실패하자 AI가 운석을 "드물게 나오게" 바꾸어 통과했다. 명세에 그 규칙이 없었으므로 모두 초록이었다. 그래서 셋을 한다.

- 규칙 글이 말한다: 조건을 통과하려고 시킨 것을 바꾸지 않는다. 부딪히면 `blocked`로 묻는다.
- AI가 짐작으로 정했거나 다르게 했다고 적은 것(`guesses`)은 앞의 실패한 시도의 것까지 모아 `moru work`의 끝과 Studio의 작업 목록에 보인다.
- 꼭 지켜야 하는 것은 할 일이 아니라 **규칙으로** `spec/`에 먼저 적는다. 그러면 AI가 무엇을 하든 기계가 막는다.

앞의 둘은 AI가 따르고 솔직할 때만 통한다. 셋째만이 보장이다.

## 기록 (`log.jsonl`)

한 줄에 하나씩, 진짜 Claude Code가 한 일이다(2026-12-30, 줄임):

```json
{"event":"ordered","task":1,"agent":"example-sprite","turn":1,"tools":["files","moru:guide","moru:explain","moru:check"],"writes":"src/art-coin.moru", …}
{"event":"started","name":"Claude Code","version":"2.1.358","model":"claude-haiku-5-5","billed":false}
{"event":"tool_call","id":"toolu_01JT…","tool":"Write","input":{"file_path":".\\src\\art-coin.moru","content":"…"}}
{"event":"tool_result","id":"toolu_01JT…","ok":true,"text":"File created successfully at: .\\src\\art-coin.moru"}
{"event":"usage","input":151023,"output":2922,"cost_usd":0.00902229}
{"event":"completed","text":"","report":{"status":"done", …}}
{"event":"checked","evidence":{"kind":"proved","what":"모든 입력에 대한 증명","ok":true, …}}
{"event":"ended","end":"passed","next":"finish", …}
```

프로젝트의 경로는 `.`으로, 사용자 폴더는 `~`로 바꾸고, 키처럼 생긴 글자는 지운다. 계정에 대한 줄은 적지 않는다. 시도 50개까지 두고 오래된 것부터 치운다.

## 정책 (`.moru/policy.json`)

없으면 이것이다: 쓰기는 `src/**` `spec/**` `art/**` `design/**` `raw/**` `proof/play/*`, 도구는 전부(셸과 웹과 승인은 처음부터 없다), 한도는 5번, 60분, $0. `cost_usd`가 0이면 쓴 만큼 돈이 나가는 로그인(API 키 등)으로는 시작하지 않는다.

## 부르는 법

| | |
|---|---|
| `moru artifacts --begin` | [대장](ARTIFACT_REGISTRY.md)을 시작한다. 만든 것을 적고 승인받을 곳이라 작업을 맡기기 전에 한 번 한다 |
| `moru agents` | 정의들과, 쓸 수 없는 정의의 까닭 |
| `moru tasks` | 작업의 목록과 상태. `--json`은 AI용 |
| `moru tasks --agent <id> --goal "…" --writes src/art-coin.moru` | 작업을 적는다 |
| `moru work` | 준비된 작업을 차례로 맡긴다. `--task 12`는 그것만. `--model haiku` |
| `moru work --task 12 --say "금색으로"` | 물어본 것에 답하고 다시 맡긴다 |
| `moru tasks --log 12-1` | 12번 작업 첫 시도의 기록 |
| `moru tasks --undo 12-1` | 그 시도가 바꾼 파일을 되돌린다. 사람만 |

Studio에서는 아래의 칸에 할 일을 적고, 생긴 작업의 [맡기기…]를 누른 뒤 Windows의 확인 창에서 정한다 ([Studio의 구조](STUDIO_ARCHITECTURE.md#ai-작업)).

## 열 역할로 맞춰 본 것 (설계)

아직 만들지 않은 역할들이다. 종류와 확인의 목록이 넉넉한지를 종이 위에서 본 것이다.

| 정의 | needs | makes | done | 새 코드가 필요한가 |
|---|---|---|---|---|
| designer | 요청 | `gdd`, `spec` | `check` (의도마다 검증 수단) | 아니오 |
| art-director | `gdd` | `art-bible`, `palette` | `exists` | 아니오 |
| pixel-artist | `art-bible`, `palette` | `sprite`, `tileset` | `art_clean`, `palette`, `size` | 아니오 |
| animator | `sprite` | `animation` | `size`, `palette` | 프레임 검사(클립의 크기와 장 수는 `moru check`가 본다. 보기 좋은지는 사람이) |
| vfx-artist | `art-bible`, `code` | `vfx` | `check`, `replay` | 아니오 |
| engineer | `spec` | `code`, `vfx`(`draw`) | `check` | 아니오 |
| level-designer | `spec`, `tileset` | `map` | `goal` | 아니오 |
| sound-designer | `gdd`, `code` | `sound`, `music` | `check` | 아니오 |
| qa | `code`, `map` | `playtest` | `replay` | 아니오 |
| director | 요청, 대장 | 작업들 | 순환 없음, 권한 안 | **예.** AI가 작업을 적는 길이 없다 |

## 승인이 필요한 것

| 승인이 필요한 것 | 보여 주는 것 |
|---|---|
| 핵심 콘셉트, 주요 플레이 변경 | 바뀐 의도와 규칙 |
| 아트 스타일, 주요 캐릭터 | 그림 A / B, 게임 화면에 넣은 모습 |
| 애니메이션 | 움직이는 미리보기 |
| 음악과 소리 | 들어 볼 수 있는 A / B |
| 돈이 드는 생성 (아직 없음) | 개수와 예상 금액 |
| 라이선스가 분명하지 않은 것 (아직 저절로 묻지 않음) | 출처와 까닭 |

승인은 그때의 내용(해시)에 붙는다. 내용이 바뀌면 승인도 풀린다. 끝난 작업은 다르다: 만든 바로 그 내용이 한 번 승인되었으면, 뒤에 다른 작업이 그것을 고쳐도 이 작업은 끝난 것이다.
