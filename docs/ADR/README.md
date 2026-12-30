# 설계 결정 기록

| 번호 | 결정 | 정한 사람 |
|---|---|---|
| [0001](0001-keep-moru-language.md) | GScript를 새로 만들지 않고 `.moru`를 발전시킨다 | 사용자 |
| [0002](0002-software-renderer.md) | 소프트웨어 렌더러를 유지한다 | 측정에 근거한 기술 판단 |
| [0003](0003-installed-cli-first.md) | 에이전트는 설치된 CLI로 먼저 움직인다 | 사용자 |
| [0004](0004-free-graphics-first.md) | 그래픽은 무료 방식으로 시작한다 | 사용자 |
| [0005](0005-tauri-studio.md) | Studio는 Tauri로 만든다 | 사용자 |
| [0006](0006-mit-excerpts-only.md) | 다른 코드의 발췌는 MIT만 | 사용자 |
| [0007](0007-project-folder-is-the-state.md) | 프로젝트 폴더가 곧 공유 상태다 | 기술 판단 |
| [0008](0008-library-and-small-mcp.md) | 코어를 라이브러리로 나누고 MCP는 작게 직접 만든다 | 기술 판단 |
| [0009](0009-agent-contract-as-data.md) | 에이전트는 코드가 아니라 자료다 | 지시에 따른 기술 판단 |
| [0010](0010-artifact-registry.md) | 결과물의 상태는 적지 않고 계산한다 | 기술 판단 |
| [0011](0011-visual-approval.md) | 주석은 그림이 아니라 게임의 한 순간에 단다 | 기술 판단 |
| [0012](0012-genre-suite.md) | 장르 독립성은 시험용 게임 셋으로 지킨다 | 지시에 따른 기술 판단 |
| [0013](0013-live-session-and-mcp.md) | 켜 둔 게임은 입력만 기억하고, MCP는 두 규격을 모두 말한다 | 지시에 따른 기술 판단 |
| [0014](0014-one-fence-for-files.md) | 파일에 닿는 길은 울타리 하나로 모은다 | 지시에 따른 기술 판단 |
| [0015](0015-marks-are-only-speed.md) | 되감기에 디딤돌을 두되, 진실은 입력이다 | 측정에 근거한 기술 판단 |
| [0016](0016-observe-by-replaying.md) | 일어난 일은 쌓지 않고, 물을 때 다시 돌려 적는다 | 지시에 따른 기술 판단 |
| [0017](0017-visuals-are-ordinary-statements.md) | 카메라, 타일, 애니메이션은 이미 있는 문장으로 풀어 쓴다 | 지시에 따른 기술 판단 |
| [0018](0018-depth-is-the-foot.md) | 깊이는 카메라를 빼기 전의 아래 끝이다 | 기술 판단 |
| [0019](0019-playback-is-state.md) | 재생은 상태이고, 한 틱에 많아야 한 장이다 | 기술 판단 |
| [0020](0020-mixer-over-winmm.md) | 믹서를 직접 만들고, 장치는 winmm으로 바로 연다 | 기술 판단 |
| [0021](0021-volume-follows-state.md) | 음량은 명령이 아니라 상태에서 셈한 값이다 | 기술 판단 |
| [0022](0022-blend-in-integers.md) | 섞기는 정수로, 묶음으로 | 측정에 근거한 기술 판단 |
| [0023](0023-terrain-from-five-pictures.md) | 이어지는 지형은 다섯 장을 넷으로 잘라 만든다 | 기술 판단 |
| [0024](0024-plays-are-kept-while-playing.md) | 남기지 않은 플레이는 끝날 때가 아니라 노는 동안 적는다 | 사용자, 방법은 측정에 근거한 기술 판단 |
| [0025](0025-integer-synthesizer-beside-the-old.md) | 새 합성기는 정수로, 옛 합성기 옆에 | 지시에 따른 기술 판단 |
| [0026](0026-layers-are-baked-reverb-is-shared.md) | 층은 미리 굽고, 되울림은 곳마다 하나를 함께 쓴다 | 기술 판단 |
| [0027](0027-pan-as-middle-and-side.md) | 좌우는 가운데와 치우침으로 셈한다 | 기술 판단 |
| [0028](0028-presets-changed-on-purpose.md) | 준비된 효과음의 파형을 일부러 바꿨다 | 사용자의 지시, 방법은 기술 판단 |
| [0029](0029-studio-beside-the-engine.md) | Studio는 엔진 옆에 따로 선 크레이트이고, Node 없이 짓는다 | 지시에 따른 기술 판단 |
| [0030](0030-raw-frames-on-request.md) | 미리보기는 날 점을 화면이 청할 때마다 한 장씩 건넨다 | 측정에 근거한 기술 판단 |
| [0031](0031-the-page-only-asks.md) | 웹 화면은 청하기만 한다: 경로도 승인도 넘기지 못한다 | 지시에 따른 기술 판단 |
| [0032](0032-approval-through-a-native-window.md) | Studio의 승인은 Windows의 확인 창에서만 나온다 (0031을 고침) | 지시에 따른 기술 판단 |
| [0033](0033-work-lives-in-dot-moru.md) | 정의와 작업은 `.moru/`에 있고, 계획은 따로 적지 않는다 | 지시에 따른 기술 판단 |
| [0034](0034-compare-the-files-themselves.md) | 무엇이 바뀌었는지는 git이 아니라 파일을 직접 견주어 안다 | 지시에 따른 기술 판단 |
| [0035](0035-a-person-leaves-a-mark.md) | 사람이 한 일은 프로젝트 밖에 표를 남긴다 | 기술 판단 |
| [0036](0036-runtime-gets-an-order.md) | 실행기는 지시만 받고, Claude Code는 좁혀서 켠다 | 지시와 직접 돌려 본 것에 근거한 기술 판단 |

뒤집을 때는 지우지 않고 새 번호로 적고, 옛 기록에 그 번호를 단다.
