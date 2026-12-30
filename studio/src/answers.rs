//! 사람의 답이 지나는 길. 일곱 명령(main.rs)과 갈라 세 플러그인으로 둔다. 권한도 따로다 (capabilities/).
//!
//! approval  화면은 "확인 창을 띄워 달라"고 청할 뿐이다. 넘기는 것은 보고 있던 것의 해시이고, 승인은 그 창에서만 나온다.
//!           명세와 결과물의 승인, 후보 고르기, 주석 닫기, AI 에게 맡기기가 모두 이 명령 하나로 온다.
//! review    보기, 듣기, 견주기, 거절, 수정 요청, 주석, 검수. 아무것도 허락하지 않는다.
//! work      작업을 적기, 덧붙여 말하기, 멈추기, 기록 보기. 적는 것은 맡기는 것이 아니다.
//!
//! 승인하거나 맡기는 명령은 어디에도 없다. 새 명령을 더할 때는 허락을 주는가로 어느 쪽인지 정한다.

use crate::confirm;
use crate::desk::Desk;
use crate::looking::Said;
use moru::review::Answer;
use serde_json::Value;
use std::sync::Arc;
use tauri::ipc::Response;
use tauri::plugin::{Builder, TauriPlugin};
use tauri::{State, WebviewWindow, Wry};

type Desks<'a> = State<'a, Arc<Desk>>;

/// 승인을 묻는 창을 띄운다. `id` 는 화면이 보이고 있던 것이다
#[tauri::command]
async fn ask(win: WebviewWindow, desk: Desks<'_>, id: String) -> Result<(), String> {
    let desk = desk.inner().clone();
    let over = window(&win)?;
    tauri::async_runtime::spawn_blocking(move || desk.approve(&id, |letter| confirm::ask(over, letter))).await.map_err(|e| e.to_string())?
}

#[tauri::command(async)]
fn refuse(desk: Desks, id: String, answer: Answer, say: String) -> Result<(), String> {
    desk.refuse(&id, answer, &say)
}

#[tauri::command(async)]
fn begin(desk: Desks) -> Result<(), String> {
    desk.begin()
}
#[tauri::command(async)]
fn inspect(desk: Desks) -> Result<(), String> {
    desk.inspect()
}
#[tauri::command(async)]
fn artifact(desk: Desks, name: String) -> Result<Value, String> {
    desk.artifact(&name)
}
#[tauri::command(async)]
fn before(desk: Desks, name: String, commit: String) -> Result<Value, String> {
    desk.before(&name, &commit)
}
#[tauri::command(async)]
fn picture(desk: Desks, name: String, commit: Option<String>) -> Result<Response, String> {
    desk.picture(&name, commit.as_deref()).map(Response::new)
}
#[tauri::command(async)]
fn compare(desk: Desks, set: String, at: String) -> Result<Response, String> {
    desk.compare(&set, &at).map(Response::new)
}
#[tauri::command(async)]
fn hear(desk: Desks, name: String) -> Result<u64, String> {
    desk.hear(&name)
}
#[tauri::command(async)]
fn hush(desk: Desks) {
    desk.hush();
}
#[tauri::command(async)]
fn still(desk: Desks) -> Result<(), String> {
    desk.still()
}
#[tauri::command(async)]
fn goto(desk: Desks, tick: u32) -> Result<(), String> {
    desk.goto(tick)
}
#[tauri::command(async)]
fn visit(desk: Desks, review: Option<u32>) -> Result<(), String> {
    desk.visit(review)
}
#[tauri::command(async)]
fn point(desk: Desks, area: [i64; 4]) -> Result<Vec<Value>, String> {
    desk.point(area)
}
#[tauri::command(async)]
fn note(desk: Desks, id: String, answer: Answer, notes: Vec<Said>, still: bool) -> Result<(), String> {
    desk.note(&id, answer, notes, still)
}

#[tauri::command(async)]
fn create(desk: Desks, agent: String, goal: String, writes: String) -> Result<u32, String> {
    desk.task(&agent, &goal, &writes)
}
#[tauri::command(async)]
fn tell(desk: Desks, task: u32, say: String) -> Result<(), String> {
    desk.tell(task, &say)
}
#[tauri::command(async)]
fn cancel(desk: Desks) {
    desk.cancel();
}
#[tauri::command(async)]
fn log(desk: Desks, run: String) -> Result<Value, String> {
    desk.log(&run)
}
#[tauri::command(async)]
fn look(desk: Desks) {
    desk.look();
}

#[cfg(windows)]
fn window(win: &WebviewWindow) -> Result<isize, String> {
    win.hwnd().map(|h| h.0 as isize).map_err(|e| e.to_string())
}
#[cfg(not(windows))]
fn window(_: &WebviewWindow) -> Result<isize, String> {
    Ok(0)
}

pub fn approval() -> TauriPlugin<Wry> {
    Builder::new("approval").invoke_handler(tauri::generate_handler![ask]).build()
}

pub fn review() -> TauriPlugin<Wry> {
    Builder::new("review").invoke_handler(tauri::generate_handler![refuse, begin, inspect, artifact, before, picture, compare, hear, hush, still, goto, visit, point, note]).build()
}

pub fn work() -> TauriPlugin<Wry> {
    Builder::new("work").invoke_handler(tauri::generate_handler![create, tell, cancel, log, look]).build()
}
