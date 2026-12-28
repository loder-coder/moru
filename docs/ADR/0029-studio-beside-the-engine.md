# 0029 Studio는 엔진 옆에 따로 선 크레이트이고, Node 없이 짓는다

2026-12-28 · 지시(기존 엔진 위의 얇은 데스크톱 환경)에 따른 기술 판단

## 상황

[0005](0005-tauri-studio.md)에서 Tauri를 골랐고 "개발에 Node가 필요하다"고 적었다. 지금의 엔진과 명령줄은 의존하는 것이 넷(`minifb` `png` `serde` `serde_json`)이고, Rust만 있으면 지어진다. Tauri는 딸려 오는 크레이트가 400개를 넘고, Windows에서는 MSVC의 리소스 컴파일러가 있어야 한다.

## 결정

- `studio/`는 **작업 공간(workspace)에 넣지 않은 별도 크레이트**다. `Cargo.lock`도 따로 있다. 엔진은 `moru = { path = ".." }`로 부른다. 엔진은 Studio를 모른다.
- 그 안을 다시 둘로 나눈다. `src/lib.rs`(folder, player, preview, desk)는 창도 Tauri도 모르는 보통의 Rust라서 창 없이 시험한다. `src/main.rs`는 단추와 화면을 잇기만 한다.
- 웹 화면은 번들러 없이 HTML, CSS, JS 파일 셋이다. `npm`이 필요 없고, 따라오는 JS 패키지가 없다.
- 새 엔진 API를 만들지 않는다. 켜 둔 게임(`Session`), 검수(`verify`), 울타리(`Fence`)를 그대로 부른다. `play.rs`에 숨어 있던 저장 파일과 게임패드를 함께 쓰도록 공개한 것이 전부다.

## 다른 길

- **작업 공간 하나로 묶기**: `cargo test`가 Tauri까지 짓게 되고, 의존 목록이 하나로 섞인다. 명령줄만 쓰는 사람과 CI가 그 값을 치른다.
- **엔진을 별도 프로그램으로 두고 MCP로 이야기하기**: 화면을 초당 60장 나르기에 맞지 않고, 이미 라이브러리로 부를 수 있다.
- **React나 Svelte**: 지금의 화면은 상태 하나를 받아 그리는 것이 전부다. 화면이 커져서 손으로 그리기 어려워지면 그때 다시 정한다.

## 따라오는 것

- `studio/`를 지으려면 MSVC 도구(Visual Studio Build Tools의 C++)와 WebView2 런타임이 있어야 한다. 엔진과 명령줄은 전처럼 없어도 된다.
- 엔진의 공개 함수를 바꾸면 Studio가 깨질 수 있다. CI가 Studio도 짓고 시험한다.
