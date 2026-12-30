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

moru new mygame       # 견본 게임과 AI용 안내가 들어 있는 새 프로젝트
cd mygame
moru run              # 창에서 플레이
claude                # 만들고 싶은 게임을 말한다. 다 되면 아래로

moru contract         # 사람이 읽을 계약: 의도와 규칙
moru accept           # 원하는 게임이 맞으면 승인 (사람이 터미널에서)
moru build -o mygame.exe    # 파일 하나짜리 배포판
```

새 프로젝트 폴더에서 Claude Code를 열고 원하는 게임을 말하면 된다. AI는 `SKILL.md` 의 순서를 따른다.

처음 열 때 Claude Code가 폴더를 신뢰하는지, `moru` 도구를 써도 되는지 묻는다. 허락하면 AI가 `moru mcp` 로 게임을 **켜 둔 채** 조작하고, 화면을 보고, 되감고, 고친 코드에서 같은 입력을 다시 돌려 볼 수 있다. 왜 그렇게 되었는지(어느 줄, 어떤 조건)도 엔진이 답한다. 다른 AI 도구에는 명령 `moru mcp 폴더` 를 stdio MCP 서버로 등록한다.

`moru new` 는 AI가 스스로 승인하지 못하게 하는 Claude Code 설정과 git 저장소도 함께 만든다. `spec.lock` 의 변경 기록이 곧 "언제 무엇을 승인했는가"다.

### 할 일 하나를 맡기기

`claude` 와 이야기하는 대신, 할 일과 쓸 수 있는 자리를 정해 하나씩 맡길 수도 있다. moru가 Claude Code(설치하고 로그인한 것)를 켜고, 끝나면 바뀐 파일을 직접 견주고 검수를 다시 돌려 확인한다.

```
moru artifacts --begin        # 결과물마다 검수와 승인을 적는 대장을 시작한다 (한 번만)
moru tasks --agent example-sprite --goal "8x8 동전 그림. 이름은 coin" --writes src/art-coin.moru
moru work                     # 준비된 작업을 차례로 맡긴다. Ctrl+C 로 멈춘다
```

만드는 역할은 `.moru/agents/` 의 파일 둘로 더한다. 들어 있는 것은 견본 하나다([작업 계약](docs/AGENT_CONTRACTS.md)).

예제 `examples/cave` 는 맵과 배열을 쓰는 점프 게임이다. `moru run examples/cave --replay can_clear` 로 기계가 찾아낸 클리어 영상을 볼 수 있다. `examples/bricks` 는 마우스로 하는 벽돌 깨기다.

## 게임에 쓸 수 있는 것

스프라이트(글자 그림 또는 PNG. 생성기가 만든 가짜 도트는 `moru art` 가 진짜 도트로 정리한다), 타일 맵(이웃을 보고 이어지는 지형, 움직이는 물), 따라가는 카메라, 앞뒤 정렬, 애니메이션, 비치는 그림자와 빛, 반짝임과 흔들림, 도형, 한글 글자 · 준비된 효과음 열 가지(층을 겹치고, 울리게 하고, 좌우에 놓을 수 있다)와 배경 음악(악보를 글자로 적는다), 음량 조절 · 키보드, 마우스, 게임패드 · 꺼도 남는 값(`save`). 모두 언어 안에 있고 다른 도구가 필요 없다.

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
- [docs/GENRE_VALIDATION.md](docs/GENRE_VALIDATION.md) — 탑다운, 플랫포머, 쿼터뷰로 하는 장르 시험
- [docs/RENDERING_ARCHITECTURE.md](docs/RENDERING_ARCHITECTURE.md) — 그리기의 구조와 측정한 속도. [카메라](docs/CAMERA_SYSTEM.md) · [타일](docs/TILEMAP_SYSTEM.md) · [애니메이션](docs/ANIMATION_SYSTEM.md) · [섞기](docs/BLENDING_SYSTEM.md) · [이어지는 타일](docs/AUTO_TILE_SYSTEM.md)
- [docs/SOUND_SYSTEM.md](docs/SOUND_SYSTEM.md) — 효과음, 음악, 음량, 소리 장치. [소리를 만드는 법](docs/SOUND_SYNTHESIS.md) · [준비된 효과음의 설계](docs/SOUND_DESIGN_GUIDE.md)
- [docs/AI_QA_OBSERVABILITY.md](docs/AI_QA_OBSERVABILITY.md) — AI가 플레이하며 문제를 찾는 도구: 일어난 일과 까닭, 지표
- [docs/AGENT_CONTRACTS.md](docs/AGENT_CONTRACTS.md) — AI에게 작업을 맡기는 방법: 정의, 권한, 확인, 다시 하기. [실행기](docs/PROVIDER_ARCHITECTURE.md)
- [docs/MCP_COMPATIBILITY.md](docs/MCP_COMPATIBILITY.md) · [docs/SECURITY_MODEL.md](docs/SECURITY_MODEL.md) · [docs/SESSION_PERFORMANCE.md](docs/SESSION_PERFORMANCE.md) — AI 도구와의 연결, 파일을 지키는 방법, 측정한 속도

데스크톱 창(Studio)에서는 프로젝트를 열어 돌려 보고, 검수 결과를 보고, 규칙과 그림·소리·맵을 하나씩 승인하거나 고칠 곳에 상자를 쳐서 돌려보낸다([보고 승인하기](docs/VISUAL_APPROVAL.md), [결과물 대장](docs/ARTIFACT_REGISTRY.md)). 아래의 칸에 할 일을 적어 Claude Code에게 맡길 수도 있다. 짓는 법과 구조는 [docs/STUDIO_ARCHITECTURE.md](docs/STUDIO_ARCHITECTURE.md)에 있다.

앞으로 만들 것(만드는 역할들, 에셋 과정)의 설계는 [제품 비전](docs/PRODUCT_VISION.md)과 [구현 순서](docs/IMPLEMENTATION_ROADMAP.md)에서 시작한다. 무엇이 되고 무엇이 아직 없는지는 [현재 상태 평가](docs/CURRENT_STATE_AUDIT.md)에 있다.

글꼴은 Galmuri11 (SIL OFL 1.1). 가져다 쓴 코드와 라이선스는 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)에 있고 `moru licenses` 로도 볼 수 있다. 만든 게임을 나눠 줄 때 함께 넣는다.
