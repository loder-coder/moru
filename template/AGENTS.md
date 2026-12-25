# 이 폴더는 Moru 게임이다

코드를 쓰기 전에 [.claude/skills/moru/SKILL.md](.claude/skills/moru/SKILL.md) 와 [LANGUAGE.md](.claude/skills/moru/LANGUAGE.md) 를 읽는다.

| 위치 | 내용 | 누가 |
|---|---|---|
| `spec/` | 의도와 규칙 | 사람이 확인하고 승인한다 |
| `src/` | 게임 코드 | AI가 쓰고 기계가 검수한다 |
| `proof/` | 판정, 보고서, 목표 도달 기록 | `moru check` 가 만든다 |
| `spec.lock` | 사람이 승인한 명세 | `moru accept` (사람만) |

끝났다고 말하기 전에 `moru check` 가 0으로 끝나야 한다.
