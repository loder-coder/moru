# 이 폴더는 Moru 게임이다

코드를 쓰기 전에 [.claude/skills/moru/SKILL.md](.claude/skills/moru/SKILL.md) 와 [LANGUAGE.md](.claude/skills/moru/LANGUAGE.md) 를 읽는다.

| 위치 | 내용 | 누가 |
|---|---|---|
| `spec/` | 의도와 규칙 | 사람이 확인하고 승인한다 |
| `src/` | 게임 코드 | AI가 쓰고 기계가 검수한다 |
| `art/` | PNG 그림 (없어도 됨) | 사람이나 AI가 넣는다 |
| `proof/` | 판정, 보고서, 목표 도달 기록 | `moru check` 가 만든다 |
| `spec.lock` | 사람이 승인한 명세 | `moru accept` 나 Studio (사람만) |
| `.moru/` | 결과물의 검수와 승인, 사람이 남긴 말, 후보, 맡긴 작업 | moru 가 적는다. AI 는 손으로 고치지 않는다 |
| `.moru/agents/` | 맡을 이의 정의: 할 수 있는 일과 쓸 수 있는 자리 | 사람이 정한다. AI 는 고치지 않는다 |

`proof/*.trace` 와 `spec.lock` 과 `.moru/` 는 저장소에 함께 커밋한다. 승인된 명세가 언제 무엇이 바뀌었는지가 거기 남는다.

`moru work` 로 맡은 작업이면 받은 글에 적힌 자리만 고치고 거기 적힌 꼴로 보고한다. 끝난 뒤에 moru 가 파일을 견주고 다시 검수한다. `moru work` 와 `moru tasks --undo` 는 사람이 부른다.

게임을 켜 둔 채 보고 조작하는 도구는 `.mcp.json` 의 `moru` 서버에 있다(`game_start`, `game_step`, `game_shot` ..). 연결되지 않았으면 `moru sim` 과 `moru shot` 을 쓴다.

일을 시작하기 전에 `notes` 도구(없으면 `moru reviews`)로 사람이 남긴 말을 읽는다. 고친 뒤에는 `note_answer`(`moru reviews --answer 3.1 --say ..`)로 답한다. 닫는 것은 사람이다.

끝났다고 말하기 전에 `moru check` 가 0으로 끝나야 한다.
