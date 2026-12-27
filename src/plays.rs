//! 남기지 않은 플레이를 proof/play/auto/ 에 저절로 남긴다. 연결이 어떻게 끝나든 남아 있도록 노는 동안 적는다.
//!
//! 끝날 때 한 번 적는 것으로는 모자란다 (Windows 의 Claude Code 2.1.358 로 잰 것): 곱게 끝나면 입력을 닫고 0.45초쯤 기다려
//! 주지만, 그쪽이 강제로 꺼지면 서버도 그 순간 함께 꺼져 아무것도 할 틈이 없다.

use crate::fence::Fence;
use crate::project;
use crate::sim::Trace;
use std::cmp::Reverse;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

const FOLDER: &str = "proof/play/auto";
/// 새로 간 것을 적는 사이. 강제로 꺼지면 많아야 이만큼을 잃는다
const EVERY: Duration = Duration::from_millis(200);

struct Play {
    game: String,
    /// 지금까지 준 입력 전부. 되감았어도 가장 멀리 간 데까지
    now: Trace,
    /// 이 연결이 만든 파일과 거기에 적힌 것
    file: Option<(String, Trace)>,
}

struct Plays {
    dir: PathBuf,
    all: Vec<Play>,
    /// 이름을 붙여 남긴 것
    named: Vec<(String, Trace)>,
    /// 이 연결의 번호. 처음 적을 때 정한다
    number: Option<u32>,
    changed: bool,
}

#[derive(Clone)]
pub struct Keeper(Arc<Mutex<Plays>>);

/// 처음이 똑같으면 긴 쪽을 다시 돌리는 동안 짧은 쪽도 지나간다
fn holds(long: &Trace, short: &Trace) -> bool {
    long.seed == short.seed && short.len() <= long.len() && short.inputs().eq(long.inputs().take(short.len() as usize))
}

impl Plays {
    fn write(&mut self) -> Result<(), String> {
        // 다른 플레이의 앞부분이거나 이름을 붙여 남긴 것은 따로 적지 않는다. 같으면 나중 것을 남긴다
        let mut order: Vec<usize> = (0..self.all.len()).collect();
        order.sort_by_key(|i| Reverse((self.all[*i].now.len(), *i)));
        let mut needed: Vec<usize> = vec![];
        for i in order {
            let t = &self.all[i].now;
            if !t.is_empty() && !self.named.iter().map(|n| &n.1).chain(needed.iter().map(|j| &self.all[*j].now)).any(|k| holds(k, t)) {
                needed.push(i);
            }
        }
        if needed.is_empty() && self.all.iter().all(|p| p.file.is_none()) {
            return Ok(());
        }
        let fence = Fence::new(&self.dir)?;
        for i in &needed {
            let p = &mut self.all[*i];
            let text = project::record(&p.now);
            let file = match &p.file {
                Some((_, was)) if *was == p.now => continue,
                Some((f, _)) => {
                    fence.write(f, text.as_bytes())?;
                    f.clone()
                }
                None => {
                    let last = || Ok::<_, String>(fence.list(FOLDER, ".trace")?.iter().filter_map(|f| f.split('-').next()?.parse::<u32>().ok()).max().unwrap_or(0));
                    let mut n = self.number.map_or_else(|| last().map(|n| n + 1), Ok)?;
                    let name = |n: u32| format!("{FOLDER}/{n:04}-{}.trace", p.game);
                    // 같은 프로젝트의 다른 서버와 겹치면 비켜 간다
                    while !fence.create(&name(n), text.as_bytes())? {
                        n += 1;
                    }
                    self.number = Some(n);
                    name(n)
                }
            };
            p.file = Some((file, p.now.clone()));
        }
        // 치우는 것은 이 연결이 만든 것뿐이고, 그것을 품은 파일을 다 적은 뒤에 한다
        for (i, p) in self.all.iter_mut().enumerate() {
            if let Some((f, _)) = p.file.take_if(|_| !needed.contains(&i)) {
                fence.remove(&f)?;
            }
        }
        Ok(())
    }
}

impl Keeper {
    pub fn new(dir: PathBuf) -> Keeper {
        Keeper(Arc::new(Mutex::new(Plays { dir, all: vec![], named: vec![], number: None, changed: false })))
    }
    fn plays(&self) -> MutexGuard<'_, Plays> {
        let mut p = self.0.lock().unwrap_or_else(|e| e.into_inner());
        p.changed = true;
        p
    }
    /// 게임이 여기까지 갔다
    pub fn heard(&self, game: &str, now: Trace) {
        let mut p = self.plays();
        match p.all.iter_mut().find(|p| p.game == game) {
            Some(p) => p.now = now,
            None => p.all.push(Play { game: game.into(), now, file: None }),
        }
    }
    /// 이름을 붙여 남겼다. 같은 이름의 옛것은 이제 없다
    pub fn named(&self, name: &str, t: Trace) {
        let mut p = self.plays();
        p.named.retain(|n| n.0 != name);
        p.named.push((name.into(), t));
    }
    /// 바뀐 것이 있으면 적는다. 못 적었으면 다음에 다시 해 본다
    pub fn write(&self) -> Result<(), String> {
        let mut p = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if p.changed {
            p.write()?;
            p.changed = false;
        }
        Ok(())
    }
    /// `over` 의 다른 끝이 사라질 때까지 틈틈이 적는다. 못 적은 까닭은 마지막에 한 번만 말한다
    pub fn watch(self, over: Receiver<()>) {
        while over.recv_timeout(EVERY) == Err(RecvTimeoutError::Timeout) {
            let _ = self.write();
        }
    }
}
