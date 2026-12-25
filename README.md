# moru (모루)

AI가 쓰고, 기계가 검수하고, 사람은 **의도와 규칙만** 읽는 2D 게임 언어와 엔진.

```
사람의 말 ──► spec/  의도와 규칙 ──► 사람이 확인하고 승인 (moru accept)
                 │
                 ▼
             src/   게임 코드 ──► moru check ──► 증명 + 실제 실행 ──► 실행 파일
                 ▲                   │
                 └──── 반례 (JSON) ───┘   AI가 고친다
```

검수를 통과하지 못했거나, 사람이 승인한 명세와 달라졌으면 실행 파일이 만들어지지 않는다.

## 써 보기

```
cargo install --path .             # moru 를 어디서나 쓸 수 있게 설치

moru new mygame                    # AI용 안내(.claude/skills/moru)까지 들어 있는 새 프로젝트
moru run mygame                    # 창에서 플레이
moru check mygame                  # 검수. 결과는 mygame/proof/REPORT.md
moru contract mygame               # 사람이 읽을 계약
moru accept mygame                 # 승인 (사람이 실행)
moru build mygame -o mygame.exe    # 파일 하나짜리 배포판
```

새 프로젝트 폴더에서 Claude Code를 열고 원하는 게임을 말하면 된다. AI는 `SKILL.md` 의 순서를 따른다.

`moru new` 는 AI가 스스로 승인하지 못하게 하는 Claude Code 설정과 git 저장소도 함께 만든다. `spec.lock` 의 변경 기록이 곧 "언제 무엇을 승인했는가"다.

예제 `examples/cave` 는 맵과 배열을 쓰는 점프 게임이다. `moru run examples/cave --replay can_clear` 로 기계가 찾아낸 클리어 영상을 볼 수 있다. `examples/bricks` 는 마우스로 하는 벽돌 깨기다.

## 게임에 쓸 수 있는 것

스프라이트(글자 그림 또는 PNG), 맵, 도형, 한글 글자 · 효과음과 배경 음악(악보를 글자로 적는다) · 키보드, 마우스, 게임패드 · 꺼도 남는 값(`save`). 모두 언어 안에 있고 다른 도구가 필요 없다.

## 무엇이 다른가

| 흔한 방식 | moru |
|---|---|
| AI가 쓴 코드를 사람이 읽고 믿는다 | 사람은 규칙을 읽고, 코드가 규칙을 지키는지는 기계가 본다 |
| 돌려 보고 괜찮으면 끝 | 모든 입력, 모든 시점에 대해 증명한다. 증명 못 하면 반례를 준다 |
| "깰 수 있는 판인가"는 사람이 해 봐야 안다 | 깨는 입력을 실제로 찾아 기록한다 |
| 테스트가 통과하면 테스트도 믿는다 | 코드를 일부러 망가뜨려 명세가 알아채는지 본다 (`moru audit`) |
| 규칙이 조용히 약해질 수 있다 | 규칙, 규칙이 쓰는 상수의 뜻, 증명 없이 믿는 가정까지 잠근다 |

## 문서

- [docs/LANGUAGE.md](docs/LANGUAGE.md) — 언어 전부 (AI가 처음에 한 번 읽는 분량)
- [docs/DESIGN.md](docs/DESIGN.md) — 검수 방식, Rattle에서 가져온 개념, 믿어야 하는 것과 한계
- [skill/SKILL.md](skill/SKILL.md) — AI의 작업 순서

글꼴은 Galmuri11 (SIL OFL 1.1, [assets/OFL.txt](assets/OFL.txt)).
