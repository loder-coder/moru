# 작업 계약

**설계 단계다. 아직 구현된 것은 없다.** 모든 역할과 모든 AI 도구가 같은 꼴을 쓴다.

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

## 승인 (`.moru/approvals.json`)

| 승인이 필요한 것 | 보여 주는 것 |
|---|---|
| 핵심 콘셉트, 주요 플레이 변경 | 바뀐 의도와 규칙 |
| 아트 스타일, 주요 캐릭터 | 그림 A / B, 게임 화면에 넣은 모습 |
| 애니메이션 | 움직이는 미리보기 |
| 음악과 소리 | 들어 볼 수 있는 A / B |
| 돈이 드는 생성 | 개수와 예상 금액 |
| 라이선스가 분명하지 않은 것 | 출처와 까닭 |
| 최종 빌드 | 검수 보고서와 플레이 |

승인은 그때의 파일 내용(해시)에 붙는다. 파일이 바뀌면 승인도 풀린다. `spec.lock`이 이미 이렇게 동작한다. 답이 없으면 그 작업만 멈추고, 기대지 않는 다른 작업은 계속한다.
