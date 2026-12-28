//! 게임 하나를 제 박자로 돌리는 줄기.
//!
//! 게임은 켜 둔 게임(Session)이 돌린다. 여기서는 틱마다 그때 누르고 있던 입력을 하나 주고, 그 틱의 화면과 소리를 내보낼 뿐이다.
//! 화면이 늦거나 빠져도 입력의 기록은 그대로이므로, 같은 입력을 다시 돌리면 같은 상태와 화면이 나온다.

use crate::preview::Preview;
use moru::code::compile;
use moru::fence::Fence;
use moru::play::{audio::Audio, pad::Pads, save_in, Store};
use moru::project::Project;
use moru::session::{Session, Setup};
use moru::vm::Input;
use serde_json::Value;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// 이만큼 넘게 밀렸으면 몰아서 돌지 않고 지금부터 다시 센다 (컴퓨터가 잠들었다 깬 때)
const LATE: Duration = Duration::from_millis(250);

/// 고정 틱의 박자.
///
/// 게임의 60번과 모니터의 59.95번은 조금 달라서, 그대로 두면 장이 닿는 때가 화면 갱신의 경계를 천천히 지나가고 그동안 장이 건너뛴다.
/// 웹 화면은 갱신이 시작될 때 장을 청하므로, 틱이 그 청 바로 뒤에 오도록 한 틱에 0.1밀리초까지만 옮긴다. 그래서 빠르기는
/// 0.6% 안에서만 달라지고, 틱마다 받는 입력과 그 결과는 달라지지 않는다.
pub struct Pace {
    each: Duration,
    due: Instant,
}

impl Pace {
    pub fn new(fps: i64) -> Pace {
        let each = Duration::from_secs(1) / fps as u32;
        Pace { each, due: Instant::now() + each }
    }

    /// 다음 틱까지 잔다
    pub fn wait(&mut self) {
        let now = Instant::now();
        if now < self.due {
            std::thread::sleep(self.due - now);
        } else if now - self.due > LATE {
            self.due = now;
        }
        self.due += self.each;
    }

    /// `waited`: 웹 화면이 장을 기다린 시간 (마이크로초). 음수면 장이 먼저 나와 그만큼 놓여 있었다.
    /// 오래 놓여 있던 장은 다음 틱에 가까운 것이 아니라 한 장 늦은 것이다. 그러니 언제나 늦추어, 청이 장을 기다리는 쪽으로 간다
    pub fn lean(&mut self, waited: i64) {
        if waited > 3000 {
            self.due -= Duration::from_micros(100);
        } else if waited < 0 {
            self.due += Duration::from_micros(100);
        }
    }
}

/// 게임이 켜진 동안 밖에 알리는 일
#[derive(Debug, PartialEq)]
pub enum News {
    /// 저장 파일을 쓰지 못한다
    Unsaved(String),
    /// 규칙이나 안전 검사가 깨져 스스로 멈췄다: 까닭과 그 틱
    Broken(Value, u32),
    /// 엔진이 돌리지 못했다
    Failed(String),
}

/// 웹 화면이 누르고 엔진이 틱마다 읽는다
#[derive(Default)]
struct Held {
    order: u64,
    keys: u16,
    /// 지난 틱 뒤에 눌린 적이 있는 키. 틱과 틱 사이에 눌렀다 떼어도 한 틱은 눌린 것이 된다
    tapped: u16,
    mouse: (i32, i32),
}

#[derive(Default)]
struct Hands {
    over: AtomicBool,
    /// 게임패드도 읽는가: Studio 의 창이 앞에 있을 때만
    front: AtomicBool,
    held: Mutex<Held>,
}

impl Hands {
    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// 어떻게 켜는가
pub struct Start {
    pub seed: i64,
    /// 소리 장치로 내보내는가
    pub sound: bool,
    /// 꺼도 남는 값을 읽고 쓰는가
    pub save: bool,
}

pub struct Player {
    hands: Arc<Hands>,
    thread: Option<JoinHandle<Option<Session>>>,
}

impl Player {
    pub fn start(p: Project, how: Start, to: Arc<Preview>, tell: impl Fn(News) + Send + 'static) -> Player {
        let hands = Arc::new(Hands::default());
        let h = hands.clone();
        let thread = std::thread::spawn(move || {
            // 엔진 안의 문제로 Studio 까지 꺼지지 않게 한다
            match catch_unwind(AssertUnwindSafe(|| run(p, how, &h, &to, &tell))) {
                Ok(Ok(s)) => return Some(s),
                Ok(Err(why)) => tell(News::Failed(why)),
                Err(_) => tell(News::Failed("엔진 안에서 문제가 생겨 멈췄습니다".into())),
            }
            None
        });
        Player { hands, thread: Some(thread) }
    }

    /// 지금 누르고 있는 키들과 마우스의 자리. `order` 는 보낸 순서이고, 늦게 온 옛것은 누른 적만 남긴다
    pub fn press(&self, order: u64, keys: u16, mouse: (i32, i32)) {
        let mut held = self.hands.held();
        held.tapped |= keys;
        if order >= held.order {
            (held.order, held.keys, held.mouse) = (order, keys, mouse);
        }
    }

    pub fn front(&self, on: bool) {
        self.hands.front.store(on, Relaxed);
    }

    /// 멈추고, 놀던 게임을 돌려준다
    pub fn stop(mut self) -> Option<Session> {
        self.end()
    }

    fn end(&mut self) -> Option<Session> {
        self.hands.over.store(true, Relaxed);
        self.thread.take()?.join().ok()?
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.end();
    }
}

fn run(p: Project, how: Start, hands: &Hands, to: &Preview, tell: &dyn Fn(News)) -> Result<Session, String> {
    let c = compile(&p.p, true);
    let mut store = if how.save && !c.saves.is_empty() { Some(Store::open(&c, save_in(&Fence::new(&p.dir)?)?)) } else { None };
    // 저장된 값은 `best=10, mode=Over` 처럼 이름으로 준다
    let save = store.iter().flat_map(|s| &s.kept).filter_map(|(n, v)| Some((n, p.p.show(p.p.states.iter().find(|s| s.name == *n)?.ty.kind, *v))));
    let save = save.map(|(n, v)| format!("{n}={}", v.as_str().map_or_else(|| v.to_string(), String::from))).collect::<Vec<_>>().join(", ");
    let mut s = Session::of(p, Setup { seed: how.seed, save, set: String::new() })?;
    let mut sound = how.sound.then(|| Audio::new(&c.sounds, &c.musics));
    let mut pads = Pads::default();
    let show = |s: &Session| {
        let cv = s.frames(&[s.tick()]).remove(0);
        to.show(s.tick(), cv.w as u32, cv.h as u32, &cv.px)
    };
    show(&s);
    let mut pace = Pace::new(c.fps);
    let mut unsaved = false;
    while s.broken.is_none() && !hands.over.load(Relaxed) {
        pace.wait();
        let mut i = {
            let mut held = hands.held();
            Input { keys: held.keys | std::mem::take(&mut held.tapped), mx: held.mouse.0, my: held.mouse.1 }
        };
        if hands.front.load(Relaxed) {
            i.keys |= pads.read();
        }
        let mut saved = vec![];
        s.step(&[i], None, &mut |_, vm| {
            if let Some(a) = &mut sound {
                a.tick_at(&vm.sounds, &vm.pans, vm.music, vm.volume());
            }
            saved = vm.saved();
        });
        if let (Some(store), None) = (&mut store, &s.broken) {
            if let (Err(e), false) = (store.keep(saved), unsaved) {
                unsaved = true;
                tell(News::Unsaved(e.to_string()));
            }
        }
        if let Some(waited) = show(&s) {
            pace.lean(waited);
        }
    }
    if let Some(v) = s.violation() {
        tell(News::Broken(v, s.tick()));
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 웹 화면이 갱신마다 장을 청한다고 치고 10초를 돌린다. 마지막 2초의 (장마다 만든 뒤 건네기까지, 빠진 장의 수, 틱의 평균 간격). 마이크로초
    fn settle(refresh: f64, begin: f64) -> (Vec<f64>, usize, f64) {
        let mut p = Pace::new(60);
        let zero = p.due;
        let (mut ask, mut lay, mut has, mut made) = (begin, None, 0, vec![0.0]);
        let (mut handed, mut lost) = (vec![], 0);
        for n in 1..=600 {
            let tick = 16_667.0 + p.due.saturating_duration_since(zero).as_secs_f64() * 1e6;
            // 이 틱보다 먼저 온 청. 새 장이 놓여 있으면 바로 받고, 없으면 이 틱을 기다린다
            let mut waited = None;
            while ask <= tick && waited.is_none() {
                if has < n - 1 {
                    lay = Some(ask - made[n - 1]);
                    (lost, has) = (lost + (n > 480) as usize * (n - 2 - has), n - 1);
                    handed.push((n, ask - made[n - 1]));
                    ask += refresh;
                } else {
                    waited = Some(tick - ask);
                }
            }
            made.push(tick);
            p.due += p.each;
            let lay = lay.take().map(|us: f64| -us);
            if let Some(us) = waited.or(lay) {
                p.lean(us as i64);
            }
            if waited.is_some() {
                has = n;
                handed.push((n, 0.0));
                while ask <= tick {
                    ask += refresh;
                }
            }
        }
        (handed.into_iter().filter(|h| h.0 > 480).map(|h| h.1).collect(), lost, (made[600] - made[480]) / 120.0)
    }

    #[test]
    fn frames_settle_right_after_the_screen_asks() {
        // 60번보다 조금 느리거나 빠른 모니터, 그리고 갱신의 어디에서 시작하든 장은 묵지 않고 빠지지 않는다
        for refresh in [16_680.0, 16_650.0] {
            for begin in (0..17).map(|k| 17_000.0 + k as f64 * 1000.0) {
                let (handed, lost, each) = settle(refresh, begin);
                assert!(handed.len() > 110 && handed.iter().all(|us| *us < 300.0) && lost == 0, "갱신 {refresh}, 시작 {begin}: 빠짐 {lost}, {handed:.0?}");
                assert!((each - refresh).abs() < 10.0, "갱신 {refresh}, 틱 {each}");
            }
        }
        // 60번이 아닌 모니터에서도 게임의 빠르기는 0.6% 안에 있다
        for refresh in [6_944.0, 8_333.0, 13_333.0, 33_333.0] {
            let (_, _, each) = settle(refresh, 20_000.0);
            assert!((each / 16_667.0 - 1.0).abs() < 0.0065, "갱신 {refresh}, 틱 {each}");
        }
    }

    #[test]
    fn a_long_sleep_is_not_made_up_for() {
        let mut p = Pace::new(100);
        let begun = Instant::now();
        (0..5).for_each(|_| p.wait());
        assert!(begun.elapsed() >= Duration::from_millis(49), "{:?}", begun.elapsed());
        // 조금 밀린 것은 따라잡고, 많이 밀린 것은 잊는다
        p.due -= Duration::from_millis(100);
        let begun = Instant::now();
        (0..5).for_each(|_| p.wait());
        assert!(begun.elapsed() < Duration::from_millis(40), "{:?}", begun.elapsed());
        p.due -= Duration::from_secs(60);
        p.wait();
        assert!(p.due > Instant::now(), "잠들었다 깬 뒤에 밀린 틱을 몰아 돈다");
    }
}
