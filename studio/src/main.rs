//! Moru Studio 의 창. 단추와 화면을 책상(desk)에 잇는 것이 전부다.
//!
//!     moru-studio [프로젝트 폴더]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;
use studio::crew::Installed;
use studio::desk::Desk;
use tauri::ipc::Response;
use tauri::webview::NewWindowResponse;
use tauri::{Emitter, Manager, RunEvent, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};

type Desks<'a> = State<'a, Arc<Desk>>;

#[tauri::command]
fn state(desk: Desks) -> Value {
    desk.state()
}

/// 폴더를 고르는 창을 띄운다. 화면은 경로를 넘길 수 없고, 사람이 그 창에서 고른 것만 열린다
#[tauri::command]
async fn choose(win: WebviewWindow, desk: Desks<'_>) -> Result<(), ()> {
    let desk = desk.inner().clone();
    if let Some(dir) = rfd::AsyncFileDialog::new().set_title("Moru 프로젝트 폴더").set_parent(&win).pick_folder().await {
        // 열지 못한 까닭은 상태로 나간다
        let _ = tauri::async_runtime::spawn_blocking(move || desk.open(dir.path())).await;
    }
    Ok(())
}

#[tauri::command(async)]
fn run(desk: Desks) {
    desk.run();
}

#[tauri::command(async)]
fn stop(desk: Desks) {
    desk.stop();
}

#[tauri::command(async)]
fn text(desk: Desks, file: String) -> Result<String, String> {
    desk.text(&file)
}

#[tauri::command]
fn press(desk: Desks, order: u64, keys: u16, x: i32, y: i32) {
    desk.press(order, keys, (x, y));
}

/// `after` 번보다 새 화면이 나오면 그것을 준다
#[tauri::command]
async fn frame(desk: Desks<'_>, after: u32) -> Result<Response, ()> {
    let (to, mut got) = tauri::async_runtime::channel(1);
    desk.preview.ask(after, Box::new(move |b| drop(to.try_send(b))));
    Ok(Response::new(got.recv().await.unwrap_or_default()))
}

/// 웹 화면은 네트워크를 쓰지 않는다. 다른 주소로 옮겨 가는 것을 막아도 WebView2 는 그 주소에 요청을 먼저 보내므로,
/// 어떤 주소도 찾지 못하게 한다. Studio 자신의 화면과 명령은 네트워크로 나가기 전에 넘겨받아 답한다. 앞의 것은 wry 의 기본값이다
const BROWSER: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --host-resolver-rules=\"MAP * ~NOTFOUND\"";

fn main() {
    // 맡은 AI 가 쓰는 MCP 서버. Claude Code 가 이 실행 파일을 `mcp <폴더> --only … --writes …` 로 켠다. 창은 띄우지 않는다
    let args: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    if args.first().is_some_and(|a| a == "mcp") {
        match moru::mcp::worker(&args[1..]) {
            Ok((dir, limits)) => return moru::mcp::serve(dir, Some(limits)),
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(2);
            }
        }
    }
    let app = tauri::Builder::default()
        .plugin(studio::answers::approval())
        .plugin(studio::answers::review())
        .plugin(studio::answers::work())
        .invoke_handler(tauri::generate_handler![state, choose, run, stop, text, press, frame])
        .setup(|app| {
            let to = app.handle().clone();
            let desk = Arc::new(Desk::new(true, Arc::new(Installed), move |name, v| drop(to.emit(name, v))));
            app.manage(desk.clone());
            WebviewWindowBuilder::new(app, "main", WebviewUrl::default())
                .title("Moru Studio")
                .inner_size(1180.0, 820.0)
                .min_inner_size(640.0, 480.0)
                .additional_browser_args(BROWSER)
                // 화면은 Studio 자신의 것만 연다
                .on_navigation(|to| to.host_str() == Some("tauri.localhost") || to.scheme() == "tauri")
                .on_new_window(|_, _| NewWindowResponse::Deny)
                .build()?;
            if let Some(dir) = std::env::args_os().nth(1) {
                std::thread::spawn(move || desk.open(&PathBuf::from(dir)));
            }
            Ok(())
        })
        .on_window_event(|win, e| {
            if let WindowEvent::Focused(on) = e {
                win.state::<Arc<Desk>>().front(*on);
            }
        })
        .build(tauri::generate_context!())
        .expect("Studio 의 창을 만들지 못함 (WebView2 런타임이 있어야 합니다)");
    app.run(|app, e| {
        // 게임이 저장을 마치고, 하던 작업을 멈추고 확인한 뒤에 나간다
        if let RunEvent::Exit = e {
            app.state::<Arc<Desk>>().leave();
        }
    });
}
