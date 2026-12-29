# 작업 계약

**설계 단계다. 아직 구현된 것은 없다.** 모든 역할과 모든 AI 도구가 같은 꼴을 쓴다.

계약은 둘이다. **에이전트 정의**는 "누가 무엇을 할 수 있는가"이고 바뀌지 않는다. **작업**(지시와 결과)은 "이번에 무엇을 하는가"이고 매번 생긴다.

## 에이전트 정의 (`agents/<id>/agent.json` + `prompt.md`)

```json
{
  "id": "pixel-artist",
  "role": "캐릭터와 타일의 도트 그림을 그린다",
  "needs":   [ { "kind": "art-bible", "approved": true }, { "kind": "palette", "approved": true } ],
  "context": [ "@task", "@needs", "@failure" ],
  "makes":   [ { "kind": "sprite", "at": "art/*.png" } ],
  "tools":   [ "files", "moru:art_import", "moru:art_check", "moru:game_shot" ],
  "writes":  [ "art/*.png", "art/assets.json" ],
  "done":    [ { "check": "art_clean" }, { "check": "palette", "of": "palette" } ],
  "approve": [ { "kind": "sprite", "when": "first" }, { "kind": "sprite", "when": "tag:main" } ],
  "fail":    { "tries": 3, "minutes": 15, "cost_usd": 0, "then": "ask" }
}
```

| 요구된 항목 | 칸 | 누가 지키게 하나 |
|---|---|---|
| Agent ID, Role | `id`, `role`, `prompt.md` | |
| Input Context | `needs`, `context` | 조율자가 모아서 넘긴다. `@failure`는 지난 시도의 반례와 화면 |
| Output Artifacts | `makes` | 조율자가 [대장](ARTIFACT_REGISTRY.md)에 올린다 |
| Allowed Tools | `tools` | 실행기가 자기 형식으로 바꾼다 (Claude Code는 `--allowedTools`) |
| File Permissions | `writes` | 끝난 뒤 git으로 실제 바뀐 파일을 본다. 밖을 건드렸으면 실패 |
| Dependencies | `needs`의 종류와 `makes`의 종류를 맞춰 **계산한다** | 조율자 |
| Completion Criteria | `done` | 조율자가 직접 돌린다 |
| Approval Requirements | `approve` | 사람의 승인이 날 때까지 다음 작업이 시작되지 않는다 |
| Failure Handling | `fail` | 조율자. `then`은 `ask`(사람에게) 또는 `skip`(없어도 되는 작업) |

### 에이전트를 더해도 바뀌지 않게 하는 규칙

1. **조율자는 역할의 이름을 모른다.** 결과물의 종류만 안다. "그림을 그리는 사람"이 아니라 "`sprite`를 만드는 정의"를 찾는다. 코드에 `if role == "artist"`가 한 번이라도 나오면 이 규칙이 깨진 것이다.
2. **실행기는 작업의 뜻을 모른다.** 글, 도구, 폴더를 받아 돌리고 사건을 돌려준다.
3. **권한은 좁아지기만 한다.** 실제 권한 = 정의 ∩ 작업 ∩ 프로젝트 정책. 작업이 정의보다 넓은 것을 요구하면 시작 전에 거절한다. 승인, `spec.lock`, `.moru/`, API 키는 어떤 정의로도 얻을 수 없다.
4. **`done`의 확인 방법은 정해진 목록에서만 고른다**: `check`(moru check), `goal`, `replay`(기록 다시 돌리기), `art_clean`, `palette`, `size`, `exists`. 정의 파일이 아무 명령이나 돌리게 하지 않는다. 그래서 **새 에이전트는 파일만 더하면 되지만, 새로운 종류의 확인은 코드다.** 이것이 이 설계의 한계다.
5. 종류(`kind`)는 늘릴 수 있다. 모르는 종류도 파일과 해시로 관리되고, 자동 확인만 없다.

### 열 역할로 맞춰 본 결과

| 정의 | needs | makes | done | 새 코드가 필요한가 |
|---|---|---|---|---|
| designer | 요청 | `gdd`, `spec` | `check` (의도마다 검증 수단) | 아니오 |
| art-director | `gdd` | `art-bible`, `palette` | `exists` | 아니오 |
| pixel-artist | `art-bible`, `palette` | `sprite`, `tileset` | `art_clean`, `palette`, `size` | 아니오 |
| animator | `sprite` | `animation` | `size`, `palette` | 프레임 검사(클립의 크기와 장 수는 `moru check`가 본다. 보기 좋은지는 사람이) |
| vfx-artist | `art-bible`, `code` | `vfx` | `check`, `replay` | 아니오 |
| engineer | `spec` | `code` | `check` | 아니오 |
| level-designer | `spec`, `tileset` | `map` | `goal` | 아니오 |
| sound-designer | `gdd`, `code` | `sound`, `music` | `check` | 아니오 |
| qa | `code`, `map` | `playtest` | `replay` | 아니오 |
| director | 요청, 대장 | `plan` | 순환 없음, 권한 안 | 아니오 |

상태는 모든 작업이 같다:

```
기다림 → 준비됨 → 도는 중 → 확인 중 ─┬→ (승인 기다림) → 끝남
             ▲                    │        └ 거절, 수정 요청 ┐
             └──── 다시 (tries 안) ◄┴─ 실패 ◄───────────────┘ ── tries 넘음 → 막힘(사람에게)
```

실행기를 만들 때(단위 7) 이 규칙을 시험으로 지킨다: 가짜 실행기로, **조율자를 고치지 않고 폴더 하나만 더해서** 처음 보는 역할(`translator`)이 순서, 권한, 승인, 실패까지 똑같이 도는가.

## 지시 (`.moru/tasks/12/task.json`)

```json
{
  "id": 12,
  "role": "artist",
  "goal": "주인공의 네 방향 걷기 4프레임",
  "reads": ["design/art.md", "design/palette.json", "art/hero.png"],
  "writes": ["art/hero_walk.png", "art/assets.json"],
  "after": [7],
  "done": [
    { "run": "moru art", "expect": "손볼 곳 0개" },
    { "picture": "art/hero_walk.png", "size": [64, 64], "palette": "design/palette.json" }
  ],
  "approve": "animation",
  "limit": { "minutes": 15, "tries": 3, "cost_usd": 0 }
}
```

- `done`은 **기계가 확인할 수 있는 것**만 적는다. 나머지는 `approve`로 사람에게 간다.
- `cost_usd`가 0이면 돈이 드는 도구를 부를 수 없다.

## 결과 (`result.json`)

```json
{
  "status": "done",
  "files": ["art/hero_walk.png", "art/assets.json"],
  "evidence": [
    { "kind": "ran", "what": "moru art", "log": "check.txt" },
    { "kind": "seen", "what": "게임 화면 40틱", "file": "walk.png" }
  ],
  "guesses": ["위쪽 걷기는 요청에 없던 방향이라 아래쪽을 본떠 그림"],
  "questions": []
}
```

`status`: `done` `failed` `blocked`(사람의 답이 필요함).

## 증거의 종류

| kind | 뜻 | 누가 만들 수 있나 |
|---|---|---|
| `proved` | 모든 입력에 대해 증명됨 | `moru check`만 |
| `ran` | 실제로 돌린 결과 | 도구 |
| `seen` | 화면이나 소리에서 관찰함. 파일이 있어야 한다 | 도구가 만든 파일 + AI의 설명 |
| `judged` | AI의 의견 | AI |
| `approved` | 사람이 승인함 | 사람만 |

- 조율자가 `proved`와 `ran`을 **직접 다시 돌려** 확인한다. AI가 적은 것을 그대로 믿지 않는다.
- `judged`만으로는 작업이 끝나지 않는다.
- `guesses`가 비어 있지 않으면 사용자에게 보인다.

## 승인 ([대장](ARTIFACT_REGISTRY.md)에 적힌다)

| 승인이 필요한 것 | 보여 주는 것 |
|---|---|
| 핵심 콘셉트, 주요 플레이 변경 | 바뀐 의도와 규칙 |
| 아트 스타일, 주요 캐릭터 | 그림 A / B, 게임 화면에 넣은 모습 |
| 애니메이션 | 움직이는 미리보기 |
| 음악과 소리 | 들어 볼 수 있는 A / B |
| 돈이 드는 생성 | 개수와 예상 금액 |
| 라이선스가 분명하지 않은 것 | 출처와 까닭 |
| 최종 빌드 | 검수 보고서와 플레이 |

승인은 그때의 내용(해시)에 붙는다. 내용이 바뀌면 승인도 풀린다. 명세(`spec.lock`)와 [결과물](ARTIFACT_REGISTRY.md)은 이미 이렇게 동작한다. 답이 없으면 그 작업만 멈추고, 기대지 않는 다른 작업은 계속한다.
