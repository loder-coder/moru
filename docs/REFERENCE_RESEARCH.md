# 레퍼런스 조사 (2026-12-27)

## 어떻게 봤나

대부분은 저장소를 내려받아 소스 구조, 라이선스 파일, 시험 코드를 보았고, 최근 커밋과 CI는 GitHub 기록으로 확인했다. game-creator, LibreSprite, agent-sprite-forge, perfectpixel-studio는 내려받지 않고 GitHub에서 필요한 파일만 보았다. **외부 저장소의 프로그램과 시험은 이 컴퓨터에서 실행하지 않았다.** 그래서 "실제로 도는가"는 CI 기록과 소스로만 판단했다. 시험 수는 시험 함수를 센 값이다.

코드를 옮겨 오는 것은 **MIT만** 한다(사용자 지시, [ADR 0006](ADR/0006-mit-excerpts-only.md)). Adopt = 가져옴, Adapt = 고쳐 옮길 예정, Reference = 생각만 참고, Reject = 쓰지 않음.

## 지시서의 목록

| 저장소 | 라이선스 | 실제로 있는 것 | 시험 | 유지보수 | 가져올 것 | 통합 비용 | 위험 | 결정 |
|---|---|---|---|---|---|---|---|---|
| kitao/pyxel-mcp | MIT | 게임을 숨겨 돌리고 화면·상태·값의 변화를 돌려주는 MCP | 482, CI 성공 | 12-22, 커밋 280 | 실행 계약: 조건까지 가기, 마지막 몇 장면, 값이 바뀔 때 | 낮음 (설계) | 낮음 | **Adapt** (2단위) |
| trebeljahr/sprite-tools | MIT | 스프라이트 시트 검사, 충돌 다각형, 아틀라스. CLI와 MCP | 977. 마지막 CI는 의존성 봇 작업의 실패 | 12-10, 커밋 274 | 시트 검사 규칙(프레임 번짐, 빈 칸 등) | 보통 (TS→Rust) | 낮음 | **Adapt** (3단위) |
| baseq/Pixel-Asset-Studio | MIT | 사람과 AI가 같은 명령으로 그리는 픽셀 편집기 | 51, CI 성공 | 09-30, 커밋 15 | "모든 편집은 명령 하나를 거친다"는 구조 | 낮음 (설계) | 한 사람, 석 달째 멈춤 | **Adapt** (설계) |
| ervareza/agent-skill-pixel-art | MIT | 코드로 만드는 캐릭터(8동작 4방향), 타일, 이펙트. Python 약 7,200줄 | 문서는 67개, 실제 시험 함수는 15개 | 11-26, 커밋 18 | 캐릭터 뼈대, 자동 타일, 이펙트 만드는 법 | 보통 | 문서가 부풀려짐. 결과를 눈으로 봐야 함 | **Adapt** (무료 그래픽) |
| Godot4-Addons/godot-agent-kit | MIT | Godot 조작 MCP, 효과음 프리셋과 작곡 스크립트 | 시험 함수 0 (점검 스크립트만) | 커밋 1개 | 스타일별 작곡 규칙(`music.py`)을 moru 악보로 | 보통 | 만든 뒤 관리 흔적 없음 | **Adapt** (소리) |
| twglhk/gamedev-agent-skills | MIT | 역할별 안내와 명령. 넘겨주기와 승인 규칙이 구체적 | 없음 | 커밋 1개 | 역할 글의 꼴: 맡은 곳, 승인, 넘기기, 끝난 조건 | 낮음 | 낮음 | **Adapt** (역할 글) |
| setcodes/gamedev-skills | MIT | 기획 안내, Godot, Blender | 없음 | 10-20, 커밋 7 | 기획자 안내와 플레이테스트 문서 | 낮음 | 낮음 | **Adapt** (역할 글) |
| emreozogul/skills | MIT | `pix`(Rust): 테두리, 섬 지우기, 색 바꾸기, 시트 | `pix`에는 없음 | 06-18, 커밋 48 | 테두리와 작은 섬 지우기 | 낮음 (Rust) | 시험 없음 | **Adapt** (필요할 때) |
| Sods2/godot-mcp | MIT | Godot 편집기 연결 도구 84개 | 361, 마지막 CI 실패 | 10-25 | 없음 (Godot 전용) | | | Reference |
| SpriteCook/skills | MIT | 유료 서비스 사용 안내. 생성 자체는 서비스가 한다 | 5 | 12-21 | 비용 확인과 재사용 규칙 | | 유료 서비스에 묶임 | Reference |
| gamedev-skills/awesome-gamedev-agent-skills | **Apache-2.0** | 엔진별 안내 83개, 여러 사람이 활발히 관리 | 410, CI 성공 | 12-20, 커밋 417 | 코드와 글은 옮기지 않음 | | MIT가 아님 | Reference |
| LibreSprite/LibreSprite | **GPL-2.0** | 완성된 스프라이트 편집기 | CI 성공 | 12-25, 커밋 5,500 | 옮기지 않음. 사용자가 외부 편집기로 쓸 수 있음 | | 옮기면 moru도 GPL이 됨 | Reference |
| PlayableIntelligence/game-creator | **서로 다름**: README는 MIT, package.json은 ISC, 라이선스 파일 없음 | 브라우저 게임 자동 제작 | 있음, CI 없음 | 11-04 | 분명해지기 전에는 옮기지 않음 | | 라이선스 불명확 | Reference |
| OREBRON/godot-mcp | **없음** | 게임을 멈추고 한 프레임씩 진행하는 MCP (Go) | 51, 마지막 CI 취소 | 12-10 | 코드 금지 | | 허락이 없음 | Reject |
| SidneyArt/GameSparker | 확인 불가 | 저장소가 열리지 않음(404). 만든 이의 공개 목록에도 없음 | | | | | | 확인 불가 |

## 더 찾은 것

| 저장소 | 라이선스 | 실제로 있는 것 | 시험 | 가져올 것 | 결정 |
|---|---|---|---|---|---|
| bamboo-b/palette-pixel-snapper, Hugo-Dz/spritefusion-pixel-snapper | MIT | 가짜 도트의 격자를 찾아 되돌리기 (Rust) | 22 / 5 | 격자 찾기, 색 맞추기 | **Adopt**: `src/snap.rs`에 발췌, 약점은 고침 |
| 0x0funky/agent-sprite-forge | MIT | 한 장에서 동작 프레임까지. 격자, 팔레트 잠금, 되풀이 구간 찾기 (Python) | 있음, 마지막 CI 실패(10-06) | 프레임 사이 색 잠금, 걷기 주기 찾기 | **Adapt** (3단위). 설명과 구조만 봤고 전부 읽지는 않음 |
| gykim80/perfectpixel-studio | MIT | 이미지 제공자 다섯을 한 꼴로 묶은 데스크톱 앱 (Go) | 있음 | 이미지 제공자 인터페이스 | **Adapt** (이미지 API를 붙일 때) |
| Donchitos/Claude-Code-Game-Studios | MIT | 역할 글 49개, 승인 관문, 조율 규칙 | 있음 | 아트 디렉터 등 역할 글, 관문의 생각 | **Adapt** (역할 글) |
| ben7am1n/Agentic-Game-Studio | MIT | 역할 글을 Claude, Codex, Hermes 형식으로 바꾸기 | 231 | 역할 글 하나를 실행기마다 바꾸는 방법 | **Adapt** (실행기) |
| bzar/sfxr-rs | MIT | sfxr 효과음 (Rust) | 0 | 필터와 프리셋 | **Adapt** (소리) |
| jmsansan/audiobox-rs | MIT | WAV·FLAC·MP3·Vorbis·Opus 읽기, 믹서 (Rust, 의존 없음) | 829 | 소리 파일과 믹서 | 소리 단계에서 검토. 6만 4천 줄이라 크레이트로 쓰는 편이 낫다 |
| estivate/ldtk_rust | MIT | LDtk 맵 읽기 | 0 | 맵 가져오기 | 맵 편집기를 정할 때 검토 |
| SuperInstance/lau-camera | MIT | 2D 카메라 (소수점, 회전) | 40, CI 성공 | 없음 | Reject: moru의 카메라는 정수이고 계산이 몇 줄이다 |

## 조사가 바꾼 것

1. **그림 정리는 새로 만들지 않고 발췌했다.** 다만 재 보니 옮긴 방식에 약점이 있어 고쳤다 ([ASSET_PIPELINE](ASSET_PIPELINE.md)).
2. **AI가 게임을 들여다보는 통로**는 pyxel-mcp가 이미 잘 풀었다. 도구의 꼴을 거기서 배운다.
3. **여러 에이전트 틀**은 대부분 글(역할 안내)이다. 실제로 순서와 파일 범위를 지키게 하는 프로그램은 찾지 못했다. 그것이 Moru가 직접 만들 부분이다.
4. **엔진을 Godot로 바꾸는 길**도 살폈다. 편집기와 그리기를 얻지만, 규칙을 모든 입력에 대해 증명하는 것과 완전히 같은 재생을 잃는다. 그것이 Moru를 만드는 이유이므로 택하지 않았다.
