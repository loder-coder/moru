//! 실행기: 바이트코드를 돌린다. 게임의 모든 상태는 `mem` 하나이므로 복사가 곧 저장이고,
//! 같은 씨앗과 같은 입력이면 언제나 같은 결과가 나온다.

use crate::code::*;
use crate::diag::Loc;
use crate::ir::Draw;
use crate::render::Canvas;
use crate::scene::{Paint, Scene, Whence};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Input {
    pub keys: u16,
    pub mx: i32,
    pub my: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Violation {
    pub code: String,
    pub loc: Loc,
    pub what: String,
    pub unit: String,
    /// 깨진 규칙
    pub rule: Option<String>,
}

pub struct Vm<'c> {
    pub c: &'c Code,
    pub mem: Vec<i64>,
    old: Vec<i64>,
    regs: Vec<i64>,
    /// 이번 틱에 튼 효과음들과, 저마다 들리는 자리 (왼쪽 -100 ~ 오른쪽 100)
    pub sounds: Vec<u16>,
    pub pans: Vec<i64>,
    /// 지금 흐르는 배경 음악
    pub music: Option<u16>,
    text: String,
    scene: Scene,
    checked: bool,
    /// 규칙의 전제가 참이었던 적이 있는가
    pub seen: Vec<bool>,
    /// 지켜보는 중이면 일어난 일을 적는다. 도는 코드와 상태는 지켜보지 않을 때와 같다
    pub watch: Option<Vec<Seen>>,
}

/// 지켜보며 적은 일 하나
#[derive(Clone, Debug)]
pub struct Seen {
    pub what: What,
    /// 그 일을 한 문장. 안쪽 호출부터 (Code::lines 의 번호)
    pub lines: Vec<u32>,
    /// 그때 돌고 있던 풀의 원소들. 안쪽부터 (메모리의 자리)
    pub near: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum What {
    /// 이제부터 이 system 이 돈다
    Unit(u16),
    /// 자리, 전, 뒤. 같은 값을 다시 쓴 것은 적지 않는다
    Set(u32, i64, i64),
    Spawn(u32),
    /// 사라진 원소의 마지막 값들
    Kill(u32, Vec<i64>),
    /// 자리가 없어 만들지 못함
    Full(u16),
    Clear(u16),
    /// 튼 효과음과, 자리를 적었으면 그 값
    Sound(u16, Option<i64>),
    Music(Option<u16>),
    /// 칠한 순서대로. 정렬 묶음 안이면 그린 순서와 다르다
    Draw(Box<Paint>),
}

type Res<T> = Result<T, Violation>;

impl<'c> Vm<'c> {
    /// `checked`는 `compile(.., true)`로 만든 코드에만 뜻이 있다.
    pub fn new(c: &'c Code, seed: i64, checked: bool) -> Vm<'c> {
        let mut mem = c.init.clone();
        mem[RNG] = seed;
        Vm {
            c,
            old: mem.clone(),
            mem,
            regs: vec![0; 256],
            sounds: vec![],
            pans: vec![],
            music: None,
            text: String::new(),
            scene: Scene::default(),
            checked,
            seen: vec![false; c.rules.len()],
            watch: None,
        }
    }

    /// 꺼도 남는 값들
    pub fn saved(&self) -> Vec<(String, i64)> {
        self.c.saves.iter().map(|s| (s.name.clone(), self.mem[s.at as usize])).collect()
    }
    /// begin 전에 부른다. 모르는 이름과 범위 밖의 값은 버린다 (초깃값이 된다).
    pub fn load(&mut self, v: &[(String, i64)]) {
        for s in &self.c.saves {
            if let Some((_, n)) = v.iter().find(|x| x.0 == s.name && (s.lo..=s.hi).contains(&x.1)) {
                self.mem[s.at as usize] = *n;
            }
        }
        self.old.clone_from(&self.mem);
    }

    pub fn begin(&mut self) -> Res<()> {
        self.unit(self.c.start, "start")?;
        if self.checked {
            self.rules("start", Loc::default(), false)?;
        }
        Ok(())
    }

    /// 값을 바꿔 넣은 뒤에 부른다: 카메라가 그 상태에서 있어야 할 자리로 간다
    pub fn settle(&mut self) -> Res<()> {
        self.unit(self.c.settle, "start")
    }

    pub fn tick(&mut self, i: Input) -> Res<()> {
        self.sounds.clear();
        self.pans.clear();
        self.mem[PREV] = self.mem[KEYS_NOW];
        self.mem[KEYS_NOW] = i.keys as i64;
        self.mem[MOUSE_X] = (i.mx as i64).clamp(0, self.c.w - 1);
        self.mem[MOUSE_Y] = (i.my as i64).clamp(0, self.c.h - 1);
        for n in 0..self.c.systems.len() {
            if self.checked {
                self.old.copy_from_slice(&self.mem);
            }
            if let Some(w) = &mut self.watch {
                w.push(Seen { what: What::Unit(n as u16), lines: vec![], near: vec![] });
            }
            let (name, loc) = &self.c.system_names[n];
            self.unit(self.c.systems[n], name)?;
            if self.checked {
                self.rules(name, *loc, true)?;
            }
        }
        Ok(())
    }

    fn unit(&mut self, f: usize, name: &str) -> Res<()> {
        self.run(f, None).map(|_| ()).map_err(|mut v| {
            v.unit = name.into();
            v
        })
    }

    fn rules(&mut self, unit: &str, loc: Loc, steps: bool) -> Res<()> {
        // 검증기와 같은 순서: each 규칙이 먼저
        let c = self.c;
        let each = |r: &usize| c.rule_names[*r].1 == "V12";
        let all = 0..c.rules.len();
        for r in all.clone().filter(each).chain(all.filter(|r| !each(r))) {
            let (name, code) = &c.rule_names[r];
            if code == "V11" && !steps {
                continue;
            }
            if self.run(self.c.rules[r], None)? == 0 {
                return Err(Violation { code: code.clone(), loc, what: format!("규칙 `{name}` 이(가) 깨짐"), unit: unit.into(), rule: Some(name.clone()) });
            }
            if !self.seen[r] {
                self.seen[r] = match self.c.premises[r] {
                    Some(f) => self.run(f, None)? != 0,
                    None => true,
                };
            }
        }
        Ok(())
    }

    pub fn draw(&mut self, canvas: &mut Canvas) -> Res<()> {
        self.scene.open(canvas);
        self.run(self.c.draw, Some(canvas)).map(|_| ())
    }

    /// 전체, 음악, 효과음의 음량 (0~100)
    pub fn volume(&self) -> [i64; 3] {
        self.c.mixer.map_or([100; 3], |at| [0, 1, 2].map(|i| self.mem[at as usize + i]))
    }

    /// 상태를 읽기만 하는 식 (규칙, 목표, 기대)
    pub fn eval(&mut self, f: usize) -> Res<i64> {
        self.run(f, None)
    }

    fn run(&mut self, f: usize, canvas: Option<&mut Canvas>) -> Res<i64> {
        // 한 실행기에서 두 벌을 만든다. 지켜보지 않을 때는 그 값을 치르지 않는다
        if self.watch.is_some() {
            self.go::<true>(f, canvas)
        } else {
            self.go::<false>(f, canvas)
        }
    }

    #[allow(clippy::redundant_closure_call)]
    fn go<const WATCH: bool>(&mut self, f: usize, mut canvas: Option<&mut Canvas>) -> Res<i64> {
        let c = self.c;
        let mut pc = c.funcs[f].at as usize;
        let mut fp = 0usize;
        let mut stack: Vec<(usize, usize)> = vec![];
        let need = c.funcs[f].regs as usize;
        if self.regs.len() < need {
            self.regs.resize(need, 0);
        }
        macro_rules! r {
            ($i:expr) => {
                self.regs[fp + $i as usize]
            };
        }
        macro_rules! bin {
            ($d:expr, $a:expr, $b:expr, $f:expr) => {{
                let f: fn(i64, i64) -> i64 = $f;
                r!($d) = f(r!($a), r!($b));
            }};
        }
        macro_rules! seen {
            ($what:expr) => {
                if WATCH {
                    let what = $what;
                    self.note(what, pc, fp, &stack);
                }
            };
        }
        loop {
            let op = c.ops[pc];
            pc += 1;
            match op {
                I::Const(d, n) => r!(d) = n,
                I::Mov(d, a) => r!(d) = r!(a),
                I::Add(d, a, b) => bin!(d, a, b, i64::wrapping_add),
                I::Sub(d, a, b) => bin!(d, a, b, i64::wrapping_sub),
                I::Mul(d, a, b) => bin!(d, a, b, i64::wrapping_mul),
                I::Div(d, a, b) => bin!(d, a, b, |a, b| a.div_euclid(b.max(1))),
                I::Mod(d, a, b) => bin!(d, a, b, |a, b| a.rem_euclid(b.max(1))),
                I::Min(d, a, b) => bin!(d, a, b, i64::min),
                I::Max(d, a, b) => bin!(d, a, b, i64::max),
                I::Eq(d, a, b) => bin!(d, a, b, |a, b| (a == b) as i64),
                I::Ne(d, a, b) => bin!(d, a, b, |a, b| (a != b) as i64),
                I::Lt(d, a, b) => bin!(d, a, b, |a, b| (a < b) as i64),
                I::Le(d, a, b) => bin!(d, a, b, |a, b| (a <= b) as i64),
                I::Neg(d, a) => r!(d) = -r!(a),
                I::Abs(d, a) => r!(d) = r!(a).abs(),
                I::Not(d, a) => r!(d) = (r!(a) == 0) as i64,
                I::Load(d, a) => r!(d) = self.mem[a as usize],
                I::LoadOld(d, a) => r!(d) = self.old[a as usize],
                I::Store(a, s) => {
                    seen!(What::Set(a, self.mem[a as usize], r!(s)));
                    self.mem[a as usize] = r!(s);
                }
                I::LoadAt(d, b, i) => r!(d) = self.mem[b as usize + r!(i) as usize],
                I::OldAt(d, b, i) => r!(d) = self.old[b as usize + r!(i) as usize],
                I::StoreAt(b, i, s) => {
                    let at = b as usize + r!(i) as usize;
                    seen!(What::Set(at as u32, self.mem[at], r!(s)));
                    self.mem[at] = r!(s);
                }
                I::RomAt(d, b, i) => r!(d) = c.rom[b as usize + r!(i) as usize],
                I::LoadF(d, e, o) => r!(d) = self.mem[r!(e) as usize + o as usize],
                I::OldF(d, e, o) => r!(d) = self.old[r!(e) as usize + o as usize],
                I::StoreF(e, o, s) => {
                    let at = r!(e) as usize + o as usize;
                    // 0번 칸은 살아 있다는 표시이고, 거기 쓰는 문장은 kill 뿐이다
                    seen!(if o == 0 { self.last_words(at) } else { What::Set(at as u32, self.mem[at], r!(s)) });
                    self.mem[at] = r!(s);
                }
                I::Jmp(t) => pc = t as usize,
                I::Jz(a, t) => {
                    if r!(a) == 0 {
                        pc = t as usize;
                    }
                }
                I::Jnz(a, t) => {
                    if r!(a) != 0 {
                        pc = t as usize;
                    }
                }
                I::Playing(d, m) => r!(d) = (self.music == Some(m)) as i64,
                I::Held(d, k) => r!(d) = self.mem[KEYS_NOW] >> k & 1,
                I::Pressed(d, k) => r!(d) = (self.mem[KEYS_NOW] & !self.mem[PREV]) >> k & 1,
                I::Rand(d, a, b) => {
                    let (lo, hi) = (r!(a), r!(b).max(r!(a)));
                    self.mem[RNG] = self.mem[RNG].wrapping_add(0x9E3779B97F4A7C15u64 as i64);
                    let mut z = self.mem[RNG] as u64;
                    z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
                    z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
                    r!(d) = lo + ((z ^ (z >> 31)) % (hi - lo + 1) as u64) as i64;
                }
                I::Alloc(d, q) => {
                    let p = &c.pools[q as usize];
                    r!(d) = -1;
                    if self.mem[p.count as usize] < p.cap as i64 {
                        for i in 0..p.cap {
                            let at = (p.base + i * p.stride) as usize;
                            if self.mem[at] == 0 {
                                self.mem[at] = 1;
                                self.mem[p.count as usize] += 1;
                                r!(d) = at as i64;
                                break;
                            }
                        }
                    }
                    seen!(if r!(d) < 0 { What::Full(q) } else { What::Spawn(r!(d) as u32) });
                }
                I::Clear(q) => {
                    let p = &c.pools[q as usize];
                    for i in 0..if WATCH { p.cap } else { 0 } {
                        let at = (p.base + i * p.stride) as usize;
                        if self.mem[at] != 0 {
                            seen!(self.last_words(at));
                        }
                    }
                    seen!(What::Clear(q));
                    self.mem[p.count as usize..(p.base + p.cap * p.stride) as usize].fill(0);
                }
                I::Fill(b, n, s) => {
                    let v = r!(s);
                    if WATCH {
                        (b..b + n).for_each(|at| seen!(What::Set(at, self.mem[at as usize], v)));
                    }
                    self.mem[b as usize..(b + n) as usize].fill(v);
                }
                I::Call(f, base) => {
                    stack.push((pc, fp));
                    fp += base as usize;
                    pc = c.funcs[f as usize].at as usize;
                    let need = fp + c.funcs[f as usize].regs as usize;
                    if self.regs.len() < need {
                        self.regs.resize(need, 0);
                    }
                }
                I::Ret => match stack.pop() {
                    Some((p, f)) => (pc, fp) = (p, f),
                    None => return Ok(self.regs[0]),
                },
                I::Play(s) => {
                    seen!(What::Sound(s, None));
                    self.sounds.push(s);
                    self.pans.push(0);
                }
                I::PlayAt(s, at) => {
                    let at = r!(at);
                    seen!(What::Sound(s, Some(at)));
                    self.sounds.push(s);
                    self.pans.push(at);
                }
                I::Music(s) => {
                    let next = (s != u16::MAX).then_some(s);
                    if next != self.music {
                        seen!(What::Music(next));
                    }
                    self.music = next;
                }
                I::TextLit(s) => self.text.push_str(&c.strings[s as usize]),
                I::TextNum(a) => {
                    use std::fmt::Write;
                    let _ = write!(self.text, "{}", r!(a));
                }
                I::Draw(d, base) => {
                    if let Some(cv) = canvas.as_deref_mut() {
                        let mut a = [0i64; 5];
                        a.iter_mut().enumerate().for_each(|(i, x)| *x = self.regs.get(fp + base as usize + i).copied().unwrap_or(0));
                        let from = if WATCH { Some(self.whence(pc, fp, &stack)) } else { None };
                        match d {
                            Draw::Tiles(i) => self.scene.tiles(cv, &c.sprites, (&c.layers[i], &c.flows), i as u16, &self.mem, [a[0], a[1]], from, self.watch.as_mut()),
                            _ => self.scene.put(cv, &c.sprites, d, a, &self.text, from, self.watch.as_mut()),
                        }
                    }
                    self.text.clear();
                }
                I::Begin(s, base) => {
                    if canvas.is_some() {
                        let v = |i: usize| self.regs.get(fp + base as usize + i).copied().unwrap_or(0);
                        self.scene.begin(s, [v(0), v(1)]);
                    }
                }
                I::End => {
                    if let Some(cv) = canvas.as_deref_mut() {
                        self.scene.end(cv, &c.sprites, self.watch.as_mut());
                    }
                }
                I::Check(a, s) => {
                    if r!(a) == 0 {
                        return Err(self.broken(s, &stack));
                    }
                }
                I::Within(a, lo, hi, s) => {
                    if r!(a) < lo || r!(a) > hi {
                        let mut v = self.broken(s, &stack);
                        v.what += &format!(" (값 {}, 허용 {lo} to {})", r!(a), if hi == i64::MAX { "∞".into() } else { hi.to_string() });
                        return Err(v);
                    }
                }
            }
        }
    }

    fn last_words(&self, at: usize) -> What {
        let p = self.c.pools.iter().find(|p| (p.base..p.base + p.cap * p.stride).contains(&(at as u32)));
        What::Kill(at as u32, p.map_or(vec![], |p| self.mem[at + 1..at + p.stride as usize].to_vec()))
    }

    /// 지켜보는 중에 일어난 일을 적는다. 어느 문장인지와, 그 문장을 싸고 있는 반복이 무엇을 가리키는지도
    #[cold]
    fn note(&mut self, what: What, pc: usize, fp: usize, stack: &[(usize, usize)]) {
        if matches!(what, What::Set(_, a, b) if a == b) {
            return;
        }
        let (lines, near) = self.whence(pc, fp, stack);
        self.watch.as_mut().unwrap().push(Seen { what, lines, near });
    }

    fn whence(&self, pc: usize, fp: usize, stack: &[(usize, usize)]) -> Whence {
        let (mut lines, mut near) = (vec![], vec![]);
        for (pc, fp) in std::iter::once(&(pc, fp)).chain(stack.iter().rev()) {
            let i = self.c.lines.partition_point(|l| (l.at as usize) < *pc);
            let Some(mut i) = i.checked_sub(1) else { continue };
            lines.push(i as u32);
            loop {
                if let Wrap::Each(slot) = self.c.lines[i].kind {
                    near.push(self.regs[fp + slot as usize] as u32);
                }
                match self.c.lines[i].up {
                    Some(up) => i = up as usize,
                    None => break,
                }
            }
        }
        (lines, near)
    }

    fn broken(&self, s: u32, stack: &[(usize, usize)]) -> Violation {
        let s = &self.c.sites[s as usize];
        let call = stack.last().filter(|_| s.caller).and_then(|x| {
            let i = self.c.calls.binary_search_by_key(&(x.0 as u32 - 1), |c| c.0).ok()?;
            Some(self.c.calls[i].1)
        });
        Violation { code: s.code.clone(), loc: call.unwrap_or(s.loc), what: s.what.clone(), unit: String::new(), rule: None }
    }
}
