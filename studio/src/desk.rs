//! 책상 하나: 연 프로젝트, 돌고 있는 게임, 기계의 검수. 웹 화면은 여기서 내는 상태만 보고 그린다.
//!
//! 세 가지를 섞지 않는다. `run` 은 지금 돌려 본 것이고, `check` 는 기계가 증명하고 확인한 것이며,
//! `approval` 은 사람이 명세를 승인했는가다. 돌아간다고 증명된 것이 아니고, 증명됐다고 승인된 것이 아니다.
//! `book` 은 결과물마다의 검수와 승인이다. 거기서도 둘은 따로 답한다. `crew` 는 AI 에게 맡긴 작업이고, 끝났다고 승인된 것이 아니다.

use crate::book::{Book, Full};
use crate::consent::{self, Asked, Letter, Subject};
use crate::crew::{self, Crew, Job, Runtime};
use crate::folder::{Checked, Folder, Stamp};
use crate::hearing::Ears;
use crate::looking::{self, Said as Words, Still};
use crate::player::{News, Player, Start};
use crate::preview::Preview;
use moru::project::Project;
use moru::registry::Shelf;
use moru::review::{self, Answer, Moment, Review};
use moru::session::{Session, Setup};
use moru::view::{view, View};
use moru::vm::Input;
use moru::work::runtime::AgentRuntime;
use moru::{art, candidates, ledger, past};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// 파일이 바뀌었는지 보는 사이
const LOOK: Duration = Duration::from_millis(500);

/// 승인이나 거절을 한 뒤에 사람에게 할 말
struct Said {
    good: bool,
    /// "승인했습니다". 명세가 다시 바뀌면 거짓이 되므로 지운다
    approved: bool,
    /// 작업에 대한 말인가. 대화 자리에 보인다
    work: bool,
    text: String,
}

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
    approval: Value,
    /// 지금 승인을 물을 수 있는 것. 화면에 보인 것과 같은 값이다
    asked: Option<Arc<Asked>>,
    /// 승인하거나 거절한 뒤에 사람에게 할 말
    answer: Option<Said>,
    /// 결과물 대장. 소스를 읽을 수 없으면 까닭
    book: Option<Result<Arc<Book>, String>>,
    /// 전체 검수([검수하기])를 하는 중인가와, 마지막으로 한 결과
    busy: bool,
    full: Full,
    /// 멈추고 살펴보는 순간
    still: Option<Still>,
    /// 이번에 들려준 소리들의 해시
    heard: HashSet<String>,
    /// 작업들. 정의나 작업을 읽을 수 없으면 까닭
    crew: Option<Result<Arc<Crew>, String>>,
    runtime: Runtime,
    /// 지금 하는 일의 소식. 없으면 null
    live: Value,
    /// 열지 못한 까닭
    trouble: Option<String>,
}

impl Now {
    fn off() -> Value {
        json!({ "is": "off" })
    }
    fn json(&self) -> Value {
        let project = self.folder.as_ref().map(|f| json!({ "name": f.name(), "dir": f.dir.display().to_string(), "files": self.files }));
        let answer = self.answer.as_ref().map(|a| {
            let mut o = json!({ "good": a.good, "said": a.text });
            if a.work {
                o["work"] = true.into();
            }
            o
        });
        let mut book = match &self.book {
            None => json!({ "loading": self.folder.is_some() }),
            Some(Ok(b)) => b.view.clone(),
            Some(Err(e)) => json!({ "trouble": e }),
        };
        book["busy"] = self.busy.into();
        let mut crew = match &self.crew {
            None => json!({}),
            Some(Ok(c)) => c.view.clone(),
            Some(Err(e)) => json!({ "trouble": e }),
        };
        crew["runtime"] = match &self.runtime {
            None => Value::Null,
            Some(Ok(r)) => json!(r),
            Some(Err(e)) => json!({ "trouble": e }),
        };
        json!({ "project": project, "run": self.run, "stale": self.stale, "unsaved": self.unsaved, "check": self.check, "approval": self.approval, "answer": answer, "book": book, "crew": crew, "live": self.live, "trouble": self.trouble })
    }
    /// 화면이 보고 있던 이름표가 가리키는 것. 검수하는 동안에는 작업 말고는 아무것도 가리키지 못한다
    fn subject(&self, id: &str) -> Result<Subject, String> {
        if let Some(s) = self.crew.as_ref().and_then(|c| c.as_ref().ok()?.asks.get(id)) {
            return Ok(s.clone());
        }
        if self.check.is_null() {
            return Err("지금은 답할 수 없습니다: 검수가 끝나지 않았습니다".into());
        }
        if let Some(a) = self.asked.as_ref().filter(|a| a.proposal.id == id) {
            return Ok(Subject::Spec(a.clone()));
        }
        let book = self.book.as_ref().and_then(|b| b.as_ref().ok());
        book.and_then(|b| b.asks.get(id)).cloned().ok_or("보고 있던 것이 지금의 것과 다릅니다. 다시 보고 누르세요".into())
    }
    fn book(&self) -> Result<Arc<Book>, String> {
        match &self.book {
            Some(Ok(b)) => Ok(b.clone()),
            Some(Err(e)) => Err(e.clone()),
            None => Err("아직 결과물을 셈하지 않았습니다".into()),
        }
    }
    fn folder(&self) -> Result<Arc<Folder>, String> {
        self.folder.clone().ok_or("연 프로젝트가 없음".into())
    }
    /// 검수를 새로 시작한다. 끝날 때까지는 승인을 물을 수 없다
    fn checking(&mut self) {
        (self.check, self.approval, self.asked) = (Value::Null, json!({ "is": "checking", "can": false, "why": ["기계가 검수하는 중입니다"] }), None);
    }
}

/// 상태와, 그것이 바뀔 때마다 알리는 곳
struct Board {
    now: Mutex<Now>,
    tell: Box<Tell>,
    /// 작업을 맡는 이. 시험에서는 가짜다
    runtime: Arc<dyn AgentRuntime>,
}

/// 알림의 이름과 내용: `state` 는 상태 전부이고, `live` 는 하는 일의 소식만이다
type Tell = dyn Fn(&'static str, Value) + Send + Sync;

impl Board {
    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// 바꾸고 알린다. 잠근 채로 알려야 늦은 상태가 새 상태를 덮지 않는다
    fn change<T>(&self, f: impl FnOnce(&mut Now) -> T) -> T {
        let mut now = self.now();
        let out = f(&mut now);
        (self.tell)("state", now.json());
        out
    }
    /// 하는 일의 소식. 자주 오므로 상태 전부를 다시 보내지 않는다
    fn news(&self, turn: u64, v: Value) {
        let mut now = self.now();
        if now.turn == turn {
            now.live = v;
            (self.tell)("live", now.live.clone());
        }
    }
    /// 실행기를 쓸 수 있는지 다시 본다. 답을 기다리지 않는다
    fn look(self: &Arc<Board>) {
        self.change(|n| n.runtime = None);
        let board = self.clone();
        std::thread::spawn(move || {
            let r = board.runtime.available();
            board.change(|n| n.runtime = Some(r));
        });
    }
}

pub struct Desk {
    pub preview: Arc<Preview>,
    board: Arc<Board>,
    /// 열고 켜고 끄는 일은 한 번에 하나씩
    one: Mutex<()>,
    /// 확인 창은 한 번에 하나만 띄운다
    asking: Mutex<()>,
    ears: Mutex<Ears>,
    job: Mutex<Option<Job>>,
    sound: bool,
}

impl Desk {
    /// `tell` 안에서 이 책상을 다시 부르면 안 된다
    /// `runtime` 은 부르는 쪽이 고른다. 시험이 모르는 사이에 이 컴퓨터의 Claude Code 를 켜지 않게 한다
    pub fn new(sound: bool, runtime: Arc<dyn AgentRuntime>, tell: impl Fn(&'static str, Value) + Send + Sync + 'static) -> Desk {
        let now = Now {
            folder: None,
            turn: 0,
            files: vec![],
            play: None,
            ran: vec![],
            front: false,
            run: Now::off(),
            stale: false,
            unsaved: None,
            check: Value::Null,
            approval: Value::Null,
            asked: None,
            answer: None,
            book: None,
            busy: false,
            full: None,
            still: None,
            heard: HashSet::new(),
            crew: None,
            runtime: None,
            live: Value::Null,
            trouble: None,
        };
        let board = Arc::new(Board { now: Mutex::new(now), tell: Box::new(tell), runtime });
        Desk { preview: Arc::default(), board, one: Mutex::new(()), asking: Mutex::new(()), ears: Mutex::default(), job: Mutex::default(), sound }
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
        let folder = match self.free().and_then(|_| Folder::open(dir)) {
            Ok(f) => Arc::new(f),
            Err(e) => {
                self.board.change(|n| n.trouble = Some(e.clone()));
                return Err(e);
            }
        };
        self.halt();
        let turn = self.board.change(|n| {
            (n.folder, n.files, n.turn) = (Some(folder.clone()), folder.files().unwrap_or_default(), n.turn + 1);
            (n.run, n.stale, n.unsaved, n.answer, n.trouble) = (Now::off(), false, None, None, None);
            (n.book, n.busy, n.full, n.still, n.heard) = (None, false, None, None, HashSet::new());
            (n.crew, n.runtime) = (None, None);
            n.checking();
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
            (n.stale, n.unsaved, n.trouble, n.still) = (false, None, None, None);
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
        self.board.change(|n| (n.run, n.stale, n.unsaved, n.still) = (Now::off(), false, None, None));
        was
    }

    /// 화면에 보인 것(`id`)의 승인을 사람에게 묻고, 좋다고 하면 적는다. `confirm` 이 사람에게 묻는 창이다.
    ///
    /// 화면은 무엇을 승인할지 정하지 못한다. 넘기는 것은 "내가 보인 것은 이것이었다"는 표시뿐이고, 지금 Rust 가 들고 있는
    /// 것과 다르면 묻지도 않는다. 적는 것은 언제나 확인 창에 보인 바로 그것이다. 명세, 결과물, 후보, 주석이 모두 이 길로 간다.
    pub fn approve(&self, id: &str, confirm: impl FnOnce(&Letter) -> Result<bool, String>) -> Result<(), String> {
        let _asking = match self.asking.try_lock() {
            Ok(g) => g,
            Err(TryLockError::Poisoned(e)) => e.into_inner(),
            Err(TryLockError::WouldBlock) => return Err("확인 창이 이미 열려 있습니다".into()),
        };
        let (subject, turn, heard) = {
            let now = self.board.now();
            (now.subject(id)?, now.turn, now.heard.clone())
        };
        if let Some(why) = subject.why() {
            return Err(why);
        }
        let work = matches!(subject, Subject::Work(_));
        if work {
            self.free()?;
        }
        self.board.change(|n| n.answer = None);
        let done = confirm(&subject.letter(&|h| heard.contains(h))).and_then(|yes| {
            let not = if work { "맡기지 않았습니다" } else { "승인하지 않았습니다" };
            if !yes {
                Err(not.into())
            } else if self.board.now().turn != turn {
                Err(format!("확인하는 동안 다른 프로젝트를 열어서 {not}"))
            } else if let Subject::Work(p) = &subject {
                self.hire(p, turn)
            } else {
                subject.accept("studio")
            }
        });
        let spec = matches!(subject, Subject::Spec(_));
        self.board.change(|n| {
            if n.turn == turn {
                n.answer = Some(match done {
                    Ok(text) => Said { good: true, approved: spec, work, text },
                    Err(e) => Said { good: false, approved: false, work, text: e },
                });
            }
        });
        Ok(())
    }

    /// 보고 있던 것을 거절하거나 고쳐 달라고 한다. 아무것도 허락하지 않으므로 확인 창은 없다
    pub fn refuse(&self, id: &str, answer: Answer, say: &str) -> Result<(), String> {
        let (folder, to) = {
            let now = self.board.now();
            (now.folder()?, now.subject(id)?.target().ok_or("이것에는 답할 수 없습니다")?)
        };
        let n = folder.refuse(to, no(answer)?, say)?;
        self.said(answer, n);
        Ok(())
    }

    fn said(&self, answer: Answer, n: u32) {
        let what = if answer == Answer::Reject { "거절" } else { "수정 요청" };
        self.board.change(|now| now.answer = Some(Said { good: true, approved: false, work: false, text: format!("{what}을 적었습니다 (.moru/reviews/{n}.json)") }));
    }

    // ---- 결과물 대장

    /// 대장을 쓰기 시작한다. 아무것도 승인하지 않는다
    pub fn begin(&self) -> Result<(), String> {
        let folder = self.board.now().folder()?;
        folder.begin()
    }

    /// 전체 검수를 뒤에서 한다. 끝나면 상태가 바뀐다
    pub fn inspect(&self) -> Result<(), String> {
        let (folder, turn) = self.board.change(|n| {
            if n.busy {
                return Err("이미 검수하는 중입니다".to_string());
            }
            let folder = n.folder()?;
            (n.busy, n.answer) = (true, None);
            Ok((folder, n.turn))
        })?;
        let board = self.board.clone();
        std::thread::spawn(move || {
            let done = catch_unwind(AssertUnwindSafe(|| folder.inspect())).unwrap_or(Err("검수하다가 엔진 안에서 문제가 생겼습니다".into()));
            board.change(|n| {
                if n.turn != turn {
                    return;
                }
                n.busy = false;
                let bad = |text| Some(Said { good: false, approved: false, work: false, text });
                n.answer = match done {
                    Err(e) => bad(e),
                    Ok((input, found, ok)) => {
                        let faults = found.values().filter(|r| r.is_err()).count();
                        n.full = Some((input, found));
                        match (ok, faults) {
                            (true, 0) => Some(Said { good: true, approved: false, work: false, text: "전체 검수를 마쳤습니다. 통과는 승인이 아닙니다".into() }),
                            (true, k) => bad(format!("전체 검수를 마쳤습니다. 결과물 {k}개가 통과하지 못했습니다")),
                            (false, _) => bad("전체 검수를 통과하지 못했습니다. 자세한 것은 proof/REPORT.md 에 있습니다".into()),
                        }
                    }
                };
            });
        });
        Ok(())
    }

    /// 결과물 하나의 자세한 것: 소스에 적힌 글, 함께 든 작은 선언, git 에 남은 옛 내용, 그림이면 출처
    pub fn artifact(&self, name: &str) -> Result<Value, String> {
        let (book, folder) = {
            let now = self.board.now();
            (now.book()?, now.folder()?)
        };
        let t = book.shelf.things.get(name).ok_or("그런 결과물이 없음")?;
        let f = folder.fence();
        let old = past::versions(f, &ledger::read(f)?.unwrap_or_default(), name, &t.hash);
        let mut o = json!({ "name": name, "written": book.shelf.written(name), "with": t.with });
        match old {
            Ok(v) => o["past"] = v.iter().map(|p| json!({ "commit": p.commit, "at": p.at, "said": p.said, "approved": p.approved, "version": p.version })).collect(),
            Err(e) => o["no_past"] = e.into(),
        }
        if let Some(n) = name.strip_prefix("art/") {
            let all = art::check(f)?;
            let one = all.iter().find(|a| a.0 == n);
            let origin = art::list(f)?.remove(n).unwrap_or(Value::Null);
            o["art"] = json!({ "is": one.map(|a| &a.1), "fix": one.map(|a| &a.2), "source": origin["source"], "license": origin["license"] });
        } else if t.lines.is_none() && !t.file.ends_with(".trace") && t.kind != "spec" {
            o["written"] = f.text(&t.file, 1 << 20)?.into();
        }
        Ok(o)
    }

    /// 그 커밋에 적혀 있던 글
    pub fn before(&self, name: &str, commit: &str) -> Result<Value, String> {
        let folder = self.board.now().folder()?;
        let (t, text) = past::thing(folder.fence(), commit, name)?;
        Ok(json!({ "written": text, "with": t.with }))
    }

    /// 결과물의 그림. 커밋을 말하면 그때의 것
    pub fn picture(&self, name: &str, commit: Option<&str>) -> Result<Vec<u8>, String> {
        let (book, folder) = {
            let now = self.board.now();
            (now.book()?, now.folder()?)
        };
        let old = commit.map(|c| past::project(folder.fence(), &book.project, c)).transpose()?;
        Ok(view(old.as_ref().unwrap_or(&book.project), name).ok_or("그림이 아님")?.packet(json!({ "fps": book.project.p.fps })))
    }

    /// 후보들을 같은 순간의 게임에 넣어 나란히. `at`: first, still, review 의 번호
    pub fn compare(&self, set: &str, at: &str) -> Result<Vec<u8>, String> {
        let (folder, moment) = {
            let now = self.board.now();
            let folder = now.folder()?;
            let m = match at {
                "first" => None,
                "still" => Some(now.still.as_ref().ok_or("멈춰 둔 순간이 없음")?.moment()?),
                k => Some(moment(&folder, k.parse().map_err(|_| "견줄 순간이 아님")?)?),
            };
            (folder, m)
        };
        let mut v = View::default();
        let mut shown = vec![];
        for s in candidates::compare(&folder.dir, set, moment.as_ref())? {
            let mut put = |i: moru::view::Image| {
                v.images.push(i);
                v.images.len() - 1
            };
            let picture = s.picture.map(&mut put);
            let (screen, trouble) = match s.screen {
                Ok(i) => (Some(put(i)), None),
                Err(e) => (None, Some(e)),
            };
            shown.push(json!({ "name": s.name, "picture": picture, "screen": screen, "trouble": trouble, "apart": s.apart }));
        }
        Ok(v.packet(json!({ "shown": shown, "tick": moment.map_or(1, |m| m.tick) })))
    }

    /// 소리 하나를 들려준다. 길이(밀리초)를 돌려준다
    pub fn hear(&self, name: &str) -> Result<u64, String> {
        let book = self.board.now().book()?;
        let hash = book.shelf.things.get(name).ok_or("그런 결과물이 없음")?.hash.clone();
        let long = self.ears.lock().unwrap_or_else(|e| e.into_inner()).play(&book.project, name, self.sound)?;
        self.board.now().heard.insert(hash);
        Ok(long)
    }
    pub fn hush(&self) {
        self.ears.lock().unwrap_or_else(|e| e.into_inner()).hush();
    }

    // ---- 멈추고 살펴보기

    fn look_at(&self, s: Still) {
        s.show(&self.preview);
        self.board.change(|n| (n.run, n.still, n.stale) = (s.json(), Some(s), false));
    }

    /// 놀던 게임을 멈추고 그 순간을 붙든다. 돌고 있지 않으면 첫 화면이다
    pub fn still(&self) -> Result<(), String> {
        let _one = self.one();
        let s = match self.halt() {
            Some(s) => s,
            None => {
                let folder = self.board.now().folder()?;
                let p = folder.load().map_err(|_| "소스에 오류가 있어 볼 수 없습니다")?;
                let mut s = Session::of(p, Setup::default())?;
                s.step(&[Input::default()], None, &mut |_, _| {});
                s
            }
        };
        self.look_at(Still::of(s));
        Ok(())
    }

    /// 지나온 아무 틱으로 간다
    pub fn goto(&self, tick: u32) -> Result<(), String> {
        let _one = self.one();
        let mut s = self.board.now().still.take().ok_or("멈춰 둔 순간이 없음")?;
        let done = s.goto(tick);
        self.look_at(s);
        done
    }

    /// 답에 적힌 순간을 지금의 코드로 연다. 번호가 없으면 지금 보고 있는 순간을 새 코드로 다시 연다
    pub fn visit(&self, review: Option<u32>) -> Result<(), String> {
        let _one = self.one();
        let (folder, m, k) = {
            let now = self.board.now();
            let folder = now.folder()?;
            match review {
                Some(k) => (folder.clone(), moment(&folder, k)?, Some(k)),
                None => {
                    let s = now.still.as_ref().ok_or("멈춰 둔 순간이 없음")?;
                    (folder, s.moment()?, s.review)
                }
            }
        };
        let p = folder.load().map_err(|_| "소스에 오류가 있어 볼 수 없습니다")?;
        let s = Still::open(p, &m, k)?;
        self.halt();
        self.look_at(s);
        Ok(())
    }

    /// 상자 안을 그린 것들
    pub fn point(&self, area: [i64; 4]) -> Result<Vec<Value>, String> {
        let now = self.board.now();
        now.still.as_ref().ok_or("멈춰 둔 순간이 없음")?.point(&now.book()?.shelf, area)
    }

    /// 주석을 단 답을 적는다. `still` 이면 멈춰 둔 순간에, 아니면 그림의 도트에 단 것이다
    pub fn note(&self, id: &str, answer: Answer, words: Vec<Words>, still: bool) -> Result<(), String> {
        let (folder, r) = {
            let now = self.board.now();
            let Subject::Thing(ask, _) = now.subject(id)? else { return Err("주석은 결과물에 답니다".into()) };
            let book = now.book()?;
            let r = if still {
                if now.stale {
                    return Err("소스가 바뀌었습니다. 새 코드로 다시 보고 적으세요".into());
                }
                now.still.as_ref().ok_or("멈춰 둔 순간이 없음")?.write(&book.shelf, &ask.name, no(answer)?, words)?
            } else {
                let mut r = Review {
                    of: ask.name.clone(),
                    version: Some(ask.version),
                    hash: ask.thing.hash.clone(),
                    answer: no(answer)?,
                    at: ledger::now(),
                    candidate: None,
                    moment: None,
                    notes: looking::notes(words)?,
                };
                review::seal(&book.project, &mut r)?;
                r
            };
            (now.folder()?, r)
        };
        let n = folder.keep(&r)?;
        self.said(answer, n);
        Ok(())
    }

    // ---- 작업

    /// 하는 일이 있으면 까닭과 함께 거절한다
    fn free(&self) -> Result<(), String> {
        let job = self.job.lock().unwrap_or_else(|e| e.into_inner());
        match job.as_ref().filter(|j| !j.over()) {
            Some(_) => Err("AI가 하던 작업이 끝나거나 멈춘 뒤에 하세요".into()),
            None => Ok(()),
        }
    }

    /// 확인 창에 보인 바로 그 작업을 시작한다
    fn hire(&self, p: &crew::Plan, turn: u64) -> Result<String, String> {
        self.free()?;
        let (board, last) = (self.board.clone(), self.board.clone());
        let folder = self.board.now().folder()?;
        let over = move |done: Result<(), String>| {
            // 끝난 모습을 먼저 셈하고 한 번에 바꾼다. 아니면 끝난 작업이 잠깐 도는 것처럼 보인다
            let runtime = last.now().runtime.clone();
            let crew = folder.crew(folder.load().ok().as_ref(), &runtime);
            last.change(|n| {
                if n.turn == turn {
                    (n.live, n.crew) = (Value::Null, Some(crew));
                    n.answer = done.err().map(|text| Said { good: false, approved: false, work: true, text });
                }
            });
        };
        *self.job.lock().unwrap_or_else(|e| e.into_inner()) = Some(Job::start(p, self.board.runtime.clone(), move |v| board.news(turn, v), over));
        Ok(format!("{}번 작업을 맡겼습니다", p.task()))
    }

    /// 하던 작업을 멈춘다. AI 를 끄고 바뀐 파일을 확인하는 것까지 조율자가 하고, 끝나면 상태가 바뀐다
    pub fn cancel(&self) {
        if let Some(j) = self.job.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            j.stop();
        }
    }

    /// 작업을 적는다. 맡기지는 않는다
    pub fn task(&self, agent: &str, goal: &str, writes: &str) -> Result<u32, String> {
        crew::create(self.board.now().folder()?.fence(), agent, goal, writes)
    }

    /// 물어본 것의 답이나 덧붙일 말. 다음 시도에 간다
    pub fn tell(&self, task: u32, say: &str) -> Result<(), String> {
        moru::work::coordinator::say(self.board.now().folder()?.fence(), task, say)
    }

    /// 시도 하나의 기록
    pub fn log(&self, run: &str) -> Result<Value, String> {
        crew::log(self.board.now().folder()?.fence(), run)
    }

    /// 그동안 설치하거나 로그인했을 수 있으므로 실행기를 다시 찾는다
    pub fn look(&self) {
        self.board.look();
    }

    /// 창을 닫을 때: 게임을 멈추고, 하던 작업을 멈추고 확인이 끝나기를 기다린다
    pub fn leave(&self) {
        self.stop();
        let job = self.job.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(j) = job {
            j.leave();
        }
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
        self.cancel();
        self.board.now().turn += 1;
    }
}

/// 거절과 수정 요청만. 승인은 이 길로 오지 못한다
fn no(answer: Answer) -> Result<Answer, String> {
    (answer != Answer::Approve).then_some(answer).ok_or("승인은 이 길로 할 수 없습니다".into())
}

/// 답에 적힌 게임의 순간
fn moment(folder: &Folder, k: u32) -> Result<Moment, String> {
    review::one(folder.fence(), k)?.moment.ok_or(format!("{k}번 답은 게임 화면에 단 것이 아님"))
}

/// 연 프로젝트를 돌보는 줄기: 파일이 바뀔 때마다 다시 검수한다. 다른 프로젝트를 열면 끝난다
fn attend(board: &Arc<Board>, preview: &Preview, folder: &Folder, turn: u64) {
    let (mut seen, mut read, mut staff) = (None, None, None);
    let mut shelf = Shelf::default();
    let mut source: Option<Project> = None;
    while board.now().turn == turn {
        let stamp = folder.stamp();
        // 대장은 게임의 검수와 따로 다시 셈한다. 승인 하나에 증명을 다시 하지 않는다
        let full = board.now().full.clone();
        let now = (folder.book(), full.as_ref().map(|f| f.0.clone()));
        let mut book = |source: &Option<Project>| {
            let Some(p) = source else { return Err("소스에 오류가 있어 결과물을 셈할 수 없습니다".to_string()) };
            let b = catch_unwind(AssertUnwindSafe(|| Book::of(p, shelf.clone(), &full))).unwrap_or(Err("결과물을 셈하다가 엔진 안에서 문제가 생겼습니다".into()))?;
            shelf = b.shelf.clone();
            Ok(Arc::new(b))
        };
        if seen.as_ref() != Some(&stamp) {
            let files = folder.files().unwrap_or_default();
            let mine = board.change(|n| {
                let mine = n.turn == turn;
                if mine {
                    n.files = files;
                    n.checking();
                    n.stale = if n.still.is_some() { seen.is_some() } else { n.play.is_some() && n.ran != stamp };
                }
                mine
            });
            if !mine {
                return;
            }
            let bad = |_| Checked {
                check: json!({ "status": "INVALID", "errors": [{ "message": "검수하다가 엔진 안에서 문제가 생겼습니다" }] }),
                approval: consent::unreadable(),
                asked: None,
                project: None,
            };
            let Checked { check, approval, asked, project } = catch_unwind(AssertUnwindSafe(|| folder.check())).unwrap_or_else(bad);
            let made = book(&project);
            source = project.clone();
            let first = project.and_then(|p| catch_unwind(AssertUnwindSafe(|| first(p))).ok()?);
            board.change(|n| {
                if n.turn == turn {
                    if n.answer.as_ref().is_some_and(|a| a.approved) && approval["is"] != "approved" {
                        n.answer = None;
                    }
                    (n.check, n.approval, n.asked, n.book) = (check, approval, asked.map(Arc::new), Some(made));
                    if let (Some(show), true) = (first, n.run["is"] == "off") {
                        show(preview);
                    }
                }
            });
            (seen, read) = (Some(stamp), Some(now));
        } else if read.as_ref() != Some(&now) {
            let made = book(&source);
            // 승인은 spec.lock 이 먼저, 언제 했는지는 대장에 그다음에 적힌다. 검수가 그 사이에 읽었을 수 있다
            let mut approval = board.now().approval.clone();
            if let (Some(p), Some(_)) = (&source, approval.get("last")) {
                consent::lately(&mut approval, p);
            }
            board.change(|n| {
                if n.turn == turn {
                    (n.book, n.approval) = (Some(made), approval);
                }
            });
            read = Some(now);
        }
        // 작업은 소스와 대장과 답이 바뀌어도 처지가 달라진다
        let runtime = board.now().runtime.clone();
        let now = (seen.clone(), folder.book(), folder.staff(), runtime.clone());
        if staff.as_ref() != Some(&now) {
            let made = folder.crew(source.as_ref(), &runtime);
            let any = made.as_ref().is_ok_and(|c| c.view["agents"].as_array().is_some_and(|a| !a.is_empty()));
            board.change(|n| {
                if n.turn == turn {
                    n.crew = Some(made);
                }
            });
            // 맡을 이가 있는 프로젝트를 처음 열었을 때만 실행기를 찾는다
            if any && staff.is_none() && runtime.is_none() {
                board.look();
            }
            staff = Some(now);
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
