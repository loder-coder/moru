//! 가짜 실행기: 적어 준 대본대로 한다. 조율자의 시험은 모두 이것으로 한다. 진짜 AI 가 하는 짓과, 하면 안 되는 짓을 다 흉내 낸다.

use super::runtime::{AgentRuntime, Event, Order, Ready, Run};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// 대본의 한 줄
pub enum Act {
    Say(&'static str),
    /// 프로젝트의 파일을 바로 고친다. 권한은 보지 않는다: 막는 것은 조율자여야 한다
    Write(&'static str, Vec<u8>),
    Remove(&'static str),
    Rename(&'static str, &'static str),
    /// 무엇이든: 링크 만들기, 사람인 척하기
    Do(Box<dyn FnOnce(&Path) + Send>),
    /// 도구를 불렀고 답을 받았다
    Tool(&'static str, Value, bool, &'static str),
    /// 여기까지 쓴 돈
    Spend(f64),
    Report(Value),
    Fail(&'static str),
    /// 멈추라고 할 때까지 아무 말이 없다
    Hang,
    /// 멈추라고 할 때까지 쉬지 않고 말한다
    Chatter,
}

/// 다 했다는 보통의 보고
pub fn done(files: &[&str]) -> Act {
    Act::Report(json!({ "status": "done", "files": files, "evidence": [], "guesses": [], "questions": [] }))
}

#[derive(Default)]
pub struct Fake {
    /// 시도마다 대본 하나. 다 쓰면 아무것도 하지 않고 비정상으로 끝난다
    pub scripts: Mutex<VecDeque<Vec<Act>>>,
    /// 받은 지시들
    pub orders: Mutex<Vec<Order>>,
    pub billed: bool,
    pub missing: Option<&'static str>,
}

impl Fake {
    pub fn of(scripts: Vec<Vec<Act>>) -> Fake {
        Fake { scripts: Mutex::new(scripts.into()), ..Fake::default() }
    }
}

impl AgentRuntime for Fake {
    fn available(&self) -> Result<Ready, String> {
        match self.missing {
            Some(why) => Err(why.into()),
            None => Ok(Ready { name: "가짜".into(), version: "0".into(), billed: self.billed }),
        }
    }

    fn start(&self, order: &Order) -> Result<Run, String> {
        self.orders.lock().unwrap().push(order.clone());
        let script = self.scripts.lock().unwrap().pop_front().unwrap_or_default();
        let (to, events) = channel();
        let stopped = Arc::new(AtomicBool::new(false));
        let (stop, dir, billed) = (stopped.clone(), order.dir.clone(), self.billed);
        let mut worker = Some(std::thread::spawn(move || {
            let say = |e| drop(to.send(e));
            say(Event::Started { name: "가짜".into(), version: "0".into(), model: "none".into(), billed });
            for (n, a) in script.into_iter().enumerate() {
                if stop.load(SeqCst) {
                    return say(Event::Cancelled);
                }
                let wait = |talk: bool| {
                    while !stop.load(SeqCst) {
                        if talk {
                            say(Event::Text { text: "아직 하는 중".into() });
                        }
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    say(Event::Cancelled);
                };
                match a {
                    Act::Say(t) => say(Event::Text { text: t.into() }),
                    Act::Write(p, b) => {
                        let at = dir.join(p);
                        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
                        std::fs::write(at, b).unwrap();
                    }
                    Act::Remove(p) => std::fs::remove_file(dir.join(p)).unwrap(),
                    Act::Rename(a, b) => std::fs::rename(dir.join(a), dir.join(b)).unwrap(),
                    Act::Do(f) => f(&dir),
                    Act::Tool(tool, input, ok, text) => {
                        say(Event::ToolCall { id: format!("t{n}"), tool: tool.into(), input });
                        say(Event::ToolResult { id: format!("t{n}"), ok, text: text.into() });
                    }
                    Act::Spend(usd) => say(Event::Usage { input: 100, output: 10, cost_usd: Some(usd) }),
                    Act::Report(v) => return say(Event::Completed { text: "다 했습니다".into(), report: Some(v) }),
                    Act::Fail(t) => return say(Event::Error { text: t.into() }),
                    Act::Hang => return wait(false),
                    Act::Chatter => return wait(true),
                }
            }
        }));
        let stop = move || {
            stopped.store(true, SeqCst);
            worker.take().map(|w| w.join());
        };
        Ok(Run { events, stop: Box::new(stop) })
    }
}
