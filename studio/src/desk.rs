//! 책상 하나: 연 프로젝트, 돌고 있는 게임, 기계의 검수. 웹 화면은 여기서 내는 상태만 보고 그린다.
//!
//! 세 가지를 섞지 않는다. `run` 은 지금 돌려 본 것이고, `check` 는 기계가 증명하고 확인한 것이며,
//! 그 안의 `spec` 은 사람이 명세를 승인했는가다. 돌아간다고 증명된 것이 아니고, 증명됐다고 승인된 것이 아니다.

use crate::folder::{Folder, Stamp};
use crate::player::{News, Player, Start};
use crate::preview::Preview;
use moru::project::Project;
use moru::session::{Session, Setup};
use moru::vm::Input;
use serde_json::{json, Value};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// 파일이 바뀌었는지 보는 사이
const LOOK: Duration = Duration::from_millis(500);

struct Now {
    folder: Option<Arc<Folder>>,
    /// 몇 번째로 연 것인가. 앞서 연 프로젝트의 늦은 소식을 버린다
    turn: u64,
    files: Vec<String>,
    play: Option<Player>,
    /// 돌고 있는 게임을 켰을 때의 파일들
    ran: Stamp,
    front: bool,
    /// off, on, broken(규칙이 깨져 멈춤), failed(돌리지 못함)
    run: Value,
    stale: bool,
    unsaved: Option<String>,
    /// null 이면 검수하는 중이다
    check: Value,
    /// 열지 못한 까닭
    trouble: Option<String>,
}

impl Now {
    fn off() -> Value {
        json!({ "is": "off" })
    }
    fn json(&self) -> Value {
        let project = self.folder.as_ref().map(|f| json!({ "name": f.name(), "dir": f.dir.display().to_string(), "files": self.files }));
        json!({ "project": project, "run": self.run, "stale": self.stale, "unsaved": self.unsaved, "check": self.check, "trouble": self.trouble })
    }
}

/// 상태와, 그것이 바뀔 때마다 알리는 곳
struct Board {
    now: Mutex<Now>,
    tell: Box<dyn Fn(Value) + Send + Sync>,
}

impl Board {
    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// 바꾸고 알린다. 잠근 채로 알려야 늦은 상태가 새 상태를 덮지 않는다
    fn change<T>(&self, f: impl FnOnce(&mut Now) -> T) -> T {
        let mut now = self.now();
        let out = f(&mut now);
        (self.tell)(now.json());
        out
    }
}

pub struct Desk {
    pub preview: Arc<Preview>,
    board: Arc<Board>,
    /// 열고 켜고 끄는 일은 한 번에 하나씩
    one: Mutex<()>,
    sound: bool,
}

impl Desk {
    /// `tell` 안에서 이 책상을 다시 부르면 안 된다
    pub fn new(sound: bool, tell: impl Fn(Value) + Send + Sync + 'static) -> Desk {
        let now = Now { folder: None, turn: 0, files: vec![], play: None, ran: vec![], front: false, run: Now::off(), stale: false, unsaved: None, check: Value::Null, trouble: None };
        Desk { preview: Arc::default(), board: Arc::new(Board { now: Mutex::new(now), tell: Box::new(tell) }), one: Mutex::new(()), sound }
    }

    pub fn state(&self) -> Value {
        self.board.now().json()
    }

    fn one(&self) -> MutexGuard<'_, ()> {
        self.one.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 돌던 게임을 멈춘다. 게임이 저장을 마치고 끝날 때까지 기다리므로 상태를 잠그지 않고 한다
    fn halt(&self) -> Option<Session> {
        let old = self.board.now().play.take();
        old.and_then(Player::stop)
    }

    /// 프로젝트를 연다. 열지 못하면 열려 있던 것은 그대로다
    pub fn open(&self, dir: &Path) -> Result<(), String> {
        let _one = self.one();
        let folder = match Folder::open(dir) {
            Ok(f) => Arc::new(f),
            Err(e) => {
                self.board.change(|n| n.trouble = Some(e.clone()));
                return Err(e);
            }
        };
        self.halt();
        let turn = self.board.change(|n| {
            (n.folder, n.files, n.turn) = (Some(folder.clone()), folder.files().unwrap_or_default(), n.turn + 1);
            (n.run, n.stale, n.unsaved, n.check, n.trouble) = (Now::off(), false, None, Value::Null, None);
            n.turn
        });
        let (board, preview) = (self.board.clone(), self.preview.clone());
        std::thread::spawn(move || attend(&board, &preview, &folder, turn));
        Ok(())
    }

    /// 처음부터 돌린다. 돌고 있었으면 멈추고 지금의 소스로 다시 켠다
    pub fn run(&self) {
        let _one = self.one();
        self.halt();
        let Some(folder) = self.board.now().folder.clone() else { return };
        let ran = folder.stamp();
        let project = folder.load();
        let seed = SystemTime::now().duration_since(UNIX_EPOCH).map_or(1, |d| d.as_nanos() as i64);
        let how = Start { seed, sound: self.sound, save: true };
        let (preview, board) = (self.preview.clone(), self.board.clone());
        self.board.change(|n| {
            (n.stale, n.unsaved, n.trouble) = (false, None, None);
            match project {
                Err(_) => n.run = json!({ "is": "failed", "why": "소스에 오류가 있어 돌릴 수 없습니다" }),
                Ok(p) => {
                    let fps = p.p.fps;
                    let play = Player::start(p, how, preview, move |news| {
                        board.change(|n| match news {
                            News::Unsaved(why) => n.unsaved = Some(why),
                            News::Broken(v, tick) => n.run = json!({ "is": "broken", "what": v, "tick": tick }),
                            News::Failed(why) => n.run = json!({ "is": "failed", "why": why }),
                        })
                    });
                    play.front(n.front);
                    (n.play, n.ran, n.run) = (Some(play), ran, json!({ "is": "on", "fps": fps }));
                }
            }
        });
    }

    /// 멈추고, 놀던 게임을 돌려준다
    pub fn stop(&self) -> Option<Session> {
        let _one = self.one();
        let was = self.halt();
        self.board.change(|n| (n.run, n.stale, n.unsaved) = (Now::off(), false, None));
        was
    }

    pub fn press(&self, order: u64, keys: u16, mouse: (i32, i32)) {
        if let Some(p) = &self.board.now().play {
            p.press(order, keys, mouse);
        }
    }

    /// 창이 앞에 있는가. 게임패드는 그때만 읽는다
    pub fn front(&self, on: bool) {
        let mut now = self.board.now();
        now.front = on;
        if let Some(p) = &now.play {
            p.front(on);
        }
    }

    pub fn text(&self, file: &str) -> Result<String, String> {
        let folder = self.board.now().folder.clone();
        folder.ok_or("연 프로젝트가 없음")?.text(file)
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        self.halt();
        self.board.now().turn += 1;
    }
}

/// 연 프로젝트를 돌보는 줄기: 파일이 바뀔 때마다 다시 검수한다. 다른 프로젝트를 열면 끝난다
fn attend(board: &Board, preview: &Preview, folder: &Folder, turn: u64) {
    let mut seen = None;
    while board.now().turn == turn {
        let stamp = folder.stamp();
        if seen.as_ref() != Some(&stamp) {
            let files = folder.files().unwrap_or_default();
            let mine = board.change(|n| {
                let mine = n.turn == turn;
                if mine {
                    (n.files, n.check) = (files, Value::Null);
                    n.stale = n.play.is_some() && n.ran != stamp;
                }
                mine
            });
            if !mine {
                return;
            }
            let (check, project) =
                catch_unwind(AssertUnwindSafe(|| folder.check())).unwrap_or_else(|_| (json!({ "status": "INVALID", "errors": [{ "message": "검수하다가 엔진 안에서 문제가 생겼습니다" }] }), None));
            let first = project.and_then(|p| catch_unwind(AssertUnwindSafe(|| first(p))).ok()?);
            board.change(|n| {
                if n.turn == turn {
                    n.check = check;
                    if let (Some(show), true) = (first, n.run["is"] == "off") {
                        show(preview);
                    }
                }
            });
            seen = Some(stamp);
        }
        std::thread::sleep(LOOK);
    }
}

/// 켜기 전에 보여 줄 첫 화면: 아무것도 누르지 않은 첫 틱
fn first(p: Project) -> Option<impl FnOnce(&Preview)> {
    let mut s = Session::of(p, Setup::default()).ok()?;
    s.step(&[Input::default()], None, &mut |_, _| {});
    let cv = s.frames(&[s.tick()]).pop()?;
    Some(move |to: &Preview| {
        to.show(s.tick(), cv.w as u32, cv.h as u32, &cv.px);
    })
}
