//! 코드 생성: IR → 레지스터 바이트코드. 틱당 최악 실행량도 여기서 함께 센다.
//!
//! checked이면 증명 의무와 같은 검사를 실행 코드에 넣는다 (시뮬레이션용).
//! 배포판은 증명이 통과했으므로 검사 없이 만든다.

use crate::diag::Loc;
use crate::ir::*;
use serde::{Deserialize, Serialize};

pub type Reg = u16;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub enum I {
    Const(Reg, i64),
    Mov(Reg, Reg),
    Add(Reg, Reg, Reg),
    Sub(Reg, Reg, Reg),
    Mul(Reg, Reg, Reg),
    Div(Reg, Reg, Reg),
    Mod(Reg, Reg, Reg),
    Min(Reg, Reg, Reg),
    Max(Reg, Reg, Reg),
    Eq(Reg, Reg, Reg),
    Ne(Reg, Reg, Reg),
    Lt(Reg, Reg, Reg),
    Le(Reg, Reg, Reg),
    Neg(Reg, Reg),
    Abs(Reg, Reg),
    Not(Reg, Reg),
    Load(Reg, u32),
    /// 이번 system이 시작할 때의 값
    LoadOld(Reg, u32),
    Store(u32, Reg),
    LoadAt(Reg, u32, Reg),
    OldAt(Reg, u32, Reg),
    StoreAt(u32, Reg, Reg),
    RomAt(Reg, u32, Reg),
    /// 원소 주소 레지스터 + 필드 위치
    LoadF(Reg, Reg, u16),
    OldF(Reg, Reg, u16),
    StoreF(Reg, u16, Reg),
    Jmp(u32),
    Jz(Reg, u32),
    Jnz(Reg, u32),
    Held(Reg, u8),
    Playing(Reg, u16),
    Pressed(Reg, u8),
    Rand(Reg, Reg, Reg),
    /// 빈 자리를 찾는다: (결과 주소 또는 -1, 풀)
    Alloc(Reg, u16),
    /// 풀을 비운다
    Clear(u16),
    Fill(u32, u32, Reg),
    /// 함수, 새 프레임의 시작 레지스터. 결과는 그 레지스터에 온다.
    Call(u32, Reg),
    Ret,
    Play(u16),
    /// 효과음과, 들리는 자리가 든 레지스터
    PlayAt(u16, Reg),
    /// u16::MAX 이면 끈다
    Music(u16),
    TextLit(u32),
    TextNum(Reg),
    Draw(Draw, Reg),
    /// 묶음의 시작. 그 값들은 이 레지스터부터
    Begin(Scope, Reg),
    End,
    /// 0이면 위반
    Check(Reg, u32),
    /// 범위 밖이면 위반
    Within(Reg, i64, i64, u32),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Site {
    pub code: String,
    pub loc: Loc,
    pub what: String,
    /// 부른 쪽의 책임(인자 범위, requires)이면 부른 줄로 보고한다
    pub caller: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PoolL {
    pub count: u32,
    pub base: u32,
    pub stride: u32,
    pub cap: u32,
}

/// 꺼도 남는 값 하나
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SaveL {
    pub name: String,
    pub at: u32,
    pub lo: i64,
    pub hi: i64,
    /// enum이면 값의 이름들. 순서가 바뀌어도 저장 파일을 읽을 수 있다
    pub names: Vec<String>,
}

/// 타일 층
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LayerL {
    pub name: String,
    pub w: i64,
    pub h: i64,
    pub right: [i64; 2],
    pub down: [i64; 2],
    /// 칸의 꼭짓점에서 본 칸의 네모: 왼쪽, 위, 오른쪽, 아래
    pub cell: [i64; 4],
    /// 가장 큰 그림까지 담는 네모
    pub reach: [i64; 4],
    /// 칸마다 (kinds 의 번호 + 1, 그 pics 의 번호). 빈 칸은 0. 바뀌는 배열이면 비었다
    pub cells: Vec<[u16; 2]>,
    /// 바뀌는 배열: 메모리의 자리와, (가장 작은 값, 거기서부터 값마다 kinds 의 번호 + 1)
    pub live: Option<(u32, i64, Vec<u16>)>,
    pub kinds: Vec<TileD>,
}

/// 타일에서 도는 클립: 지금 장이 있는 메모리의 자리와, 장마다 그림 * 2 + 뒤집기
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FlowL {
    pub name: String,
    pub at: u32,
    pub pics: Vec<i64>,
}

impl LayerL {
    /// 칸의 네모 안에서 그림의 자리: 아래 가운데에 맞춘다
    pub fn place(&self, w: i64, h: i64) -> [i64; 2] {
        stand(self.cell, w, h)
    }
    /// 칸 하나의 그림
    pub fn pic(&self, x: i64, y: i64, mem: &[i64]) -> Option<Pic> {
        let i = y * self.w + x;
        let [kind, nth] = match &self.live {
            None => self.cells[i as usize],
            Some((from, lo, ids)) => {
                let id = |i: i64| mem[*from as usize + i as usize];
                let kind = usize::try_from(id(i) - lo).ok().and_then(|n| ids.get(n)).copied().filter(|k| *k > 0)?;
                [kind, self.kinds[kind as usize - 1].choose((x, y), (self.w, self.h), id) as u16]
            }
        };
        (kind > 0).then(|| self.kinds[kind as usize - 1].pics[nth as usize])
    }

    fn new(p: &Program, d: &LayerD, arr: &[u32]) -> LayerL {
        let [l, t, r, b] = extent(d.right, d.down);
        let mut o = LayerL { name: d.name.clone(), w: d.w, h: d.h, right: d.right, down: d.down, cell: [l, t, r, b], reach: [l, t, r, b], cells: vec![], live: None, kinds: d.kinds.clone() };
        // 한 클립의 그림은 모두 크기가 같다
        let sprite = |x: &Pic| match x {
            Pic::Sprite(s) => Some(&p.sprites[*s]),
            Pic::Flow(f) => Some(&p.sprites[p.flows[*f].pics[0] as usize / 2]),
            Pic::Color(_) => None,
        };
        for s in d.kinds.iter().flat_map(|k| &k.pics).filter_map(sprite) {
            let [x, y] = o.place(s.w, s.h);
            o.reach = [o.reach[0].min(x), o.reach[1].min(y), o.reach[2].max(x + s.w), b];
        }
        let shown = |v: i64| d.kinds.iter().position(|k| k.id == v && !k.pics.is_empty()).map_or(0, |i| i as u16 + 1);
        // 바뀌지 않는 칸은 무엇을 그릴지 지금 모두 정해 둔다
        let fixed = |v: &[i64]| {
            let one = |(i, id): (usize, &i64)| match shown(*id) {
                0 => [0, 0],
                k => [k, d.kinds[k as usize - 1].choose((i as i64 % d.w, i as i64 / d.w), (d.w, d.h), |i| v[i as usize]) as u16],
            };
            v.iter().enumerate().map(one).collect()
        };
        match d.grid {
            Grid::Map(m) => o.cells = fixed(&p.maps[m].cells),
            Grid::Array(a) if p.arrays[a].konst => o.cells = fixed(&p.arrays[a].init),
            Grid::Array(a) => {
                let ids = || d.kinds.iter().map(|k| k.id);
                let (lo, hi) = (ids().min().unwrap_or(0), ids().max().unwrap_or(0));
                o.live = Some((arr[a], lo, (lo..=hi).map(shown).collect()));
            }
        }
        o
    }

    /// 한 화면에 보일 수 있는 칸의 가장 많은 수 (어림)
    fn most(&self, w: i64, h: i64) -> u64 {
        let [l, t, r, b] = self.reach;
        let area = (self.right[0] * self.down[1] - self.right[1] * self.down[0]).abs().max(1);
        let near = (w + (r - l) * 2) * (h + (b - t) * 2) / area + self.w + self.h;
        near.min(self.w * self.h) as u64
    }
}

/// 문장 하나가 어느 줄에서 왔고 무엇에 싸여 있는가. 실행에는 쓰지 않고 지켜볼 때만 읽는다 (watch.rs)
#[derive(Clone, Copy, Debug)]
pub struct Line {
    pub at: u32,
    pub loc: Loc,
    /// 바로 바깥의 조건이나 반복
    pub up: Option<u32>,
    pub kind: Wrap,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wrap {
    /// 싸지 않거나, 수를 세는 반복
    Plain,
    /// 조건이 참이라서, match 의 가지라서
    When,
    /// 조건이 거짓이라서, 풀이 가득 차서
    Else,
    /// 풀의 원소를 담는 지역 슬롯
    Each(Reg),
}

/// 함수 하나: 시작 위치와 프레임 크기
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Func {
    pub at: u32,
    pub regs: u16,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Code {
    pub title: String,
    pub w: i64,
    pub h: i64,
    pub scale: i64,
    pub fps: i64,
    pub ops: Vec<I>,
    pub funcs: Vec<Func>,
    pub init: Vec<i64>,
    pub rom: Vec<i64>,
    pub pools: Vec<PoolL>,
    pub strings: Vec<String>,
    pub sites: Vec<Site>,
    /// (부르는 명령의 위치, 소스 위치). 위치 순
    pub calls: Vec<(u32, Loc)>,
    pub sprites: Vec<SpriteD>,
    pub sounds: Vec<SoundD>,
    pub musics: Vec<MusicD>,
    /// 음량의 자리: 전체, 음악, 효과음
    pub mixer: Option<u32>,
    pub saves: Vec<SaveL>,
    pub layers: Vec<LayerL>,
    pub flows: Vec<FlowL>,
    pub start: usize,
    pub settle: usize,
    pub systems: Vec<usize>,
    pub draw: usize,
    pub system_names: Vec<(String, Loc)>,
    pub rules: Vec<usize>,
    /// 이름과 어겼을 때의 코드
    pub rule_names: Vec<(String, String)>,
    /// 규칙이 `A implies B` 꼴이면 A
    pub premises: Vec<Option<usize>>,
    pub goals: Vec<(usize, Option<usize>)>,
    pub expects: Vec<Vec<usize>>,
    /// 한 틱(모든 system + draw)에서 실행될 수 있는 명령의 최댓값
    pub worst: u64,
    /// 위치 순. 배포 파일에는 넣지 않는다
    #[serde(skip)]
    pub lines: Vec<Line>,
}

pub const RNG: usize = 0;
pub const PREV: usize = 1;
pub const KEYS_NOW: usize = 2;
pub const MOUSE_X: usize = 3;
pub const MOUSE_Y: usize = 4;
pub const STATE: u32 = 5;

struct Gen<'a> {
    /// 지금 fn/action의 들머리 검사를 만드는 중인가
    entry: bool,
    p: &'a Program,
    c: Code,
    checked: bool,
    locals: &'a [Local],
    bnd: Vec<(i128, i128)>,
    next: Reg,
    max: Reg,
    cost: u64,
    arr: Vec<u32>,
    /// 식이 읽는 맵만 싣는다. 그리기만 하는 맵은 층이 더 작게 갖고 있다
    map: Vec<Option<u32>>,
    fns: Vec<usize>,
    fn_cost: Vec<u64>,
    acts: Vec<usize>,
    act_cost: Vec<u64>,
    in_old: bool,
    /// 지금 문장을 바로 싸고 있는 줄
    up: Option<u32>,
}

pub fn compile(p: &Program, checked: bool) -> Code {
    let mut c = Code {
        title: p.title.clone(),
        w: p.w,
        h: p.h,
        scale: p.scale,
        fps: p.fps,
        sprites: p.sprites.clone(),
        sounds: p.sounds.clone(),
        musics: p.musics.clone(),
        mixer: p.mixer.map(|i| STATE + i as u32),
        saves: (p.states.iter().enumerate())
            .filter(|s| s.1.saved)
            .map(|(i, s)| {
                let names = if let Kind::Enum(e) = s.ty.kind { p.enums[e].variants.clone() } else { vec![] };
                SaveL { name: s.name.clone(), at: STATE + i as u32, lo: s.ty.lo, hi: s.ty.hi, names }
            })
            .collect(),
        init: vec![0; STATE as usize],
        ..Default::default()
    };
    c.init.extend(p.states.iter().map(|s| s.init));
    let mut arr = vec![];
    for a in &p.arrays {
        if a.konst {
            arr.push(c.rom.len() as u32);
            c.rom.extend(&a.init);
        } else {
            arr.push(c.init.len() as u32);
            c.init.extend(&a.init);
        }
    }
    c.flows = p.flows.iter().map(|f| FlowL { name: f.name.clone(), at: STATE + f.state as u32 + 1, pics: f.pics.clone() }).collect();
    c.layers = p.layers.iter().map(|d| LayerL::new(p, d, &arr)).collect();
    for q in &p.pools {
        let stride = q.fields.len() as u32 + 1;
        let count = c.init.len() as u32;
        c.pools.push(PoolL { count, base: count + 1, stride, cap: q.cap as u32 });
        c.init.resize(c.init.len() + 1 + (stride as i64 * q.cap) as usize, 0);
    }
    let mut g = Gen {
        p,
        entry: false,
        c,
        checked,
        locals: &[],
        bnd: vec![],
        next: 0,
        max: 0,
        cost: 0,
        arr,
        map: vec![None; p.maps.len()],
        fns: vec![usize::MAX; p.fns.len()],
        fn_cost: vec![0; p.fns.len()],
        acts: vec![usize::MAX; p.actions.len()],
        act_cost: vec![0; p.actions.len()],
        in_old: false,
        up: None,
    };
    for i in 0..p.fns.len() {
        g.function(i);
    }
    for i in 0..p.actions.len() {
        g.action(i);
    }
    g.c.start = g.body(&p.start);
    g.c.settle = g.body(&p.settle);
    let mut worst = 0;
    for s in &p.systems {
        g.cost = 0;
        let f = g.body(&s.body);
        worst += g.cost;
        g.c.systems.push(f);
        g.c.system_names.push((s.name.clone(), s.loc));
    }
    g.cost = 0;
    g.c.draw = g.body(&p.draw);
    g.c.worst = worst + g.cost;
    for r in &p.rules {
        let pool = if let RuleKind::Each(q) = r.kind { Some(q) } else { None };
        let f = g.pure(&r.locals, &r.e, pool);
        g.c.rules.push(f);
        let code = match r.kind {
            RuleKind::Always => "V10",
            RuleKind::Step => "V11",
            RuleKind::Each(_) => "V12",
        };
        g.c.rule_names.push((r.name.clone(), code.into()));
        // each 규칙의 전제는 "그런 원소가 있었는가"
        let pre = match &r.e.k {
            K::Bin(Op::Implies, a, _) => {
                let e = match pool {
                    Some(q) => exists(q, (**a).clone(), r.loc),
                    None => (**a).clone(),
                };
                Some(e)
            }
            _ => pool.map(|q| exists(q, E { k: K::Lit(1), kind: Kind::Bool, loc: r.loc }, r.loc)),
        };
        let f = pre.map(|e| g.pure(&r.locals, &e, None));
        g.c.premises.push(f);
    }
    for x in &p.goals {
        let a = g.pure(&x.locals, &x.reach, None);
        let b = x.toward.as_ref().map(|e| g.pure(&x.locals, e, None));
        g.c.goals.push((a, b));
    }
    for s in &p.scenarios {
        let v = s.steps.iter().filter_map(|x| if let Act::Expect(e) = &x.0 { Some(g.pure(&s.locals, e, None)) } else { None }).collect();
        g.c.expects.push(v);
    }
    g.c
}

/// each 규칙의 원소 자리(0번)로 c인 원소가 있는가
fn exists(q: usize, c: E, loc: Loc) -> E {
    E { k: K::Agg(Box::new(Agg { how: How::Any, over: Over::Pool(q), slot: 0, body: c, text: String::new() })), kind: Kind::Bool, loc }
}

impl<'a> Gen<'a> {
    fn emit(&mut self, i: I) -> usize {
        self.cost += 1;
        self.c.ops.push(i);
        self.c.ops.len() - 1
    }
    fn tmp(&mut self) -> Reg {
        self.next += 1;
        self.max = self.max.max(self.next);
        self.next - 1
    }
    fn here(&self) -> u32 {
        self.c.ops.len() as u32
    }
    fn patch(&mut self, at: usize) {
        let h = self.here();
        match &mut self.c.ops[at] {
            I::Jmp(t) | I::Jz(_, t) | I::Jnz(_, t) => *t = h,
            _ => unreachable!(),
        }
    }
    fn site(&mut self, code: &str, loc: Loc, what: String) -> u32 {
        self.c.sites.push(Site { code: code.into(), loc, what, caller: self.entry });
        self.c.sites.len() as u32 - 1
    }
    fn within(&mut self, r: Reg, lo: i64, hi: i64, code: &str, loc: Loc, what: impl FnOnce() -> String) {
        if self.checked {
            let s = self.site(code, loc, what());
            self.emit(I::Within(r, lo, hi, s));
        }
    }
    fn check(&mut self, e: &E, code: &str, loc: Loc, what: impl FnOnce() -> String) {
        if self.checked {
            let keep = self.next;
            let r = self.tmp();
            self.ev(e, r);
            let s = self.site(code, loc, what());
            self.emit(I::Check(r, s));
            self.next = keep;
        }
    }

    fn begin(&mut self, locals: &'a [Local]) -> u32 {
        self.locals = locals;
        self.bnd = locals.iter().map(|l| l.ty.map_or((0, 0), |t| (t.lo as i128, t.hi as i128))).collect();
        self.next = locals.len() as Reg;
        self.max = self.next + 1;
        self.up = None;
        self.here()
    }
    fn end(&mut self, at: u32) -> usize {
        self.emit(I::Ret);
        self.c.funcs.push(Func { at, regs: self.max + 1 });
        self.c.funcs.len() - 1
    }
    fn body(&mut self, b: &'a Body) -> usize {
        let at = self.begin(&b.locals);
        self.block(&b.stmts);
        self.end(at)
    }
    /// 식 하나를 계산하는 함수. 풀을 주면 살아 있는 모든 원소에 대해 참인지 본다.
    fn pure(&mut self, locals: &'a [Local], e: &E, all: Option<usize>) -> usize {
        let at = self.begin(locals);
        let r = self.tmp();
        match all {
            None => self.ev(e, r),
            Some(q) => {
                self.emit(I::Const(r, 1));
                self.each(q, 0, |g| {
                    g.ev(e, r);
                    Some(g.emit(I::Jz(r, 0)))
                });
            }
        }
        self.emit(I::Mov(0, r));
        self.end(at)
    }
    fn function(&mut self, i: usize) {
        if self.fns[i] != usize::MAX {
            return;
        }
        let f = &self.p.fns[i];
        let mut need = vec![];
        f.requires.iter().chain(&f.ensures).chain([&f.body]).for_each(|e| {
            e.walk(&mut |x| {
                if let K::Call(j, _) = x.k {
                    need.push(j)
                }
            })
        });
        need.into_iter().for_each(|j| self.function(j));
        self.cost = 0;
        let at = self.begin(&f.locals);
        self.entry = true;
        for (j, p) in f.params.iter().enumerate() {
            self.within(j as Reg, p.1.lo, p.1.hi, "V01", f.loc, || format!("{}({})", f.name, p.0));
        }
        for r in &f.requires {
            self.check(r, "V07", r.loc, || format!("fn {} requires", f.name));
        }
        self.entry = false;
        let out = f.params.len() as Reg;
        self.ev(&f.body, out);
        self.within(out, f.ret.lo, f.ret.hi, "V01", f.loc, || format!("{} 의 결과", f.name));
        for r in &f.ensures {
            self.check(r, "V08", r.loc, || format!("fn {} ensures", f.name));
        }
        self.emit(I::Mov(0, out));
        self.fns[i] = self.end(at);
        self.fn_cost[i] = self.cost;
    }
    fn action(&mut self, i: usize) {
        if self.acts[i] != usize::MAX {
            return;
        }
        fn calls(b: &[St], out: &mut Vec<usize>) {
            for s in b {
                match &s.k {
                    S::Do(a, _) => out.push(*a),
                    S::If(_, a, b) => {
                        calls(a, out);
                        calls(b, out);
                    }
                    S::Match(_, v) => v.iter().for_each(|x| calls(&x.1, out)),
                    S::ForPool { body, .. } | S::ForRange { body, .. } | S::Scope(_, _, body) => calls(body, out),
                    S::Spawn(_, _, b) => calls(b, out),
                    _ => {}
                }
            }
        }
        let a = &self.p.actions[i];
        let mut need = vec![];
        calls(&a.body.stmts, &mut need);
        need.into_iter().for_each(|j| self.action(j));
        self.cost = 0;
        let at = self.begin(&a.body.locals);
        self.entry = true;
        for (j, p) in a.params.iter().enumerate() {
            self.within(j as Reg, p.1.lo, p.1.hi, "V01", a.loc, || format!("{}({})", a.name, p.0));
        }
        for r in &a.requires {
            self.check(r, "V07", r.loc, || format!("action {} requires", a.name));
        }
        self.entry = false;
        self.block(&a.body.stmts);
        self.acts[i] = self.end(at);
        self.act_cost[i] = self.cost;
    }

    /// 살아 있는 원소마다 f. f가 돌려준 점프는 반복 밖으로 나간다.
    fn each(&mut self, q: usize, slot: usize, f: impl FnOnce(&mut Self) -> Option<usize>) {
        let l = self.c.pools[q].clone();
        let keep = self.next;
        let (end, step, alive) = (self.tmp(), self.tmp(), self.tmp());
        let el = slot as Reg;
        self.emit(I::Const(el, l.base as i64));
        self.emit(I::Const(end, (l.base + l.stride * l.cap) as i64));
        self.emit(I::Const(step, l.stride as i64));
        let before = self.cost;
        let top = self.here();
        self.emit(I::Lt(alive, el, end));
        let out = self.emit(I::Jz(alive, 0));
        self.emit(if self.in_old { I::OldF(alive, el, 0) } else { I::LoadF(alive, el, 0) });
        let skip = self.emit(I::Jz(alive, 0));
        let brk = f(self);
        self.patch(skip);
        self.emit(I::Add(el, el, step));
        self.emit(I::Jmp(top));
        self.patch(out);
        if let Some(b) = brk {
            self.patch(b);
        }
        self.cost = before + (self.cost - before).saturating_mul(l.cap as u64);
        self.next = keep;
    }

    /// 상수 범위의 첨자마다 f
    fn span(&mut self, lo: i64, hi: i64, slot: usize, f: impl FnOnce(&mut Self) -> Option<usize>) {
        let keep = self.next;
        let (end, t, one) = (self.tmp(), self.tmp(), self.tmp());
        let i = slot as Reg;
        self.emit(I::Const(i, lo));
        self.emit(I::Const(end, hi));
        self.emit(I::Const(one, 1));
        let before = self.cost;
        let top = self.here();
        self.emit(I::Le(t, i, end));
        let out = self.emit(I::Jz(t, 0));
        let brk = f(self);
        self.emit(I::Add(i, i, one));
        self.emit(I::Jmp(top));
        self.patch(out);
        if let Some(b) = brk {
            self.patch(b);
        }
        self.cost = before + (self.cost - before).saturating_mul((hi - lo + 1) as u64);
        self.next = keep;
    }

    fn ev(&mut self, e: &E, to: Reg) {
        let keep = self.next;
        self.ev_in(e, to);
        self.next = keep;
    }
    fn val(&mut self, e: &E) -> Reg {
        if let K::Local(i) = e.k {
            return i as Reg;
        }
        let r = self.tmp();
        self.ev(e, r);
        r
    }
    fn index(&mut self, i: &E, n: i64, name: &str) -> Reg {
        let r = self.val(i);
        self.within(r, 0, n - 1, "V02", i.loc, || format!("`{name}` 첨자"));
        r
    }

    fn ev_in(&mut self, e: &E, to: Reg) {
        match &e.k {
            K::Lit(n) => drop(self.emit(I::Const(to, *n))),
            K::State(i) => {
                let a = STATE + *i as u32;
                self.emit(if self.in_old { I::LoadOld(to, a) } else { I::Load(to, a) });
            }
            K::Local(i) => {
                if *i as Reg != to {
                    self.emit(I::Mov(to, *i as Reg));
                }
            }
            K::Field(..) | K::Alive(_) => {
                let (s, f) = if let K::Field(s, f) = e.k {
                    (s as Reg, f as u16 + 1)
                } else if let K::Alive(s) = e.k {
                    (s as Reg, 0)
                } else {
                    unreachable!()
                };
                self.emit(if self.in_old { I::OldF(to, s, f) } else { I::LoadF(to, s, f) });
            }
            K::Id(s) => {
                let l = self.c.pools[self.locals[*s].pool.unwrap()].clone();
                let k = self.tmp();
                self.emit(I::Const(k, l.base as i64));
                self.emit(I::Sub(to, *s as Reg, k));
                self.emit(I::Const(k, l.stride as i64));
                self.emit(I::Div(to, to, k));
            }
            K::Arr(a, i) => {
                let d = &self.p.arrays[*a];
                let r = self.index(i, d.init.len() as i64, &d.name);
                let b = self.arr[*a];
                self.emit(match (d.konst, self.in_old) {
                    (true, _) => I::RomAt(to, b, r),
                    (_, true) => I::OldAt(to, b, r),
                    _ => I::LoadAt(to, b, r),
                });
            }
            K::Map(m, x, y) => {
                let d = &self.p.maps[*m];
                let x = self.index(x, d.w, &d.name);
                let y = self.index(y, d.h, &d.name);
                let k = self.tmp();
                self.emit(I::Const(k, d.w));
                self.emit(I::Mul(k, y, k));
                self.emit(I::Add(k, k, x));
                let rom = &mut self.c.rom;
                let at = *self.map[*m].get_or_insert_with(|| {
                    rom.extend(&d.cells);
                    (rom.len() - d.cells.len()) as u32
                });
                self.emit(I::RomAt(to, at, k));
            }
            K::Count(q) => {
                let a = self.c.pools[*q].count;
                self.emit(if self.in_old { I::LoadOld(to, a) } else { I::Load(to, a) });
            }
            K::Held(k) => drop(self.emit(I::Held(to, *k))),
            K::Playing(m) => drop(self.emit(I::Playing(to, *m as u16))),
            K::Pressed(k) => drop(self.emit(I::Pressed(to, *k))),
            K::MouseX => drop(self.emit(I::Load(to, MOUSE_X as u32))),
            K::MouseY => drop(self.emit(I::Load(to, MOUSE_Y as u32))),
            K::Not(a) => {
                let a = self.val(a);
                self.emit(I::Not(to, a));
            }
            K::Neg(a) => {
                let a = self.val(a);
                self.emit(I::Neg(to, a));
            }
            K::Abs(a) => {
                let a = self.val(a);
                self.emit(I::Abs(to, a));
            }
            K::Min(a, b) => {
                let (a, b) = (self.val(a), self.val(b));
                self.emit(I::Min(to, a, b));
            }
            K::Max(a, b) => {
                let (a, b) = (self.val(a), self.val(b));
                self.emit(I::Max(to, a, b));
            }
            K::If(c, a, b) => {
                // to가 조건·갈래 안에서 읽는 지역일 수 있으므로 임시 레지스터에 만든다
                let (r, t) = (self.val(c), self.tmp());
                let j = self.emit(I::Jz(r, 0));
                self.ev(a, t);
                let k = self.emit(I::Jmp(0));
                self.patch(j);
                self.ev(b, t);
                self.patch(k);
                self.emit(I::Mov(to, t));
            }
            K::Bin(op @ (Op::And | Op::Or | Op::Implies), a, b) => {
                let t = self.tmp();
                self.ev(a, t);
                if *op == Op::Implies {
                    self.emit(I::Not(t, t));
                }
                let j = self.emit(if *op == Op::And { I::Jz(t, 0) } else { I::Jnz(t, 0) });
                self.ev(b, t);
                self.patch(j);
                self.emit(I::Mov(to, t));
            }
            K::Bin(op, a, b) => {
                let (a, b) = (self.val(a), self.val(b));
                if matches!(op, Op::Div | Op::Mod) {
                    self.within(b, 1, i64::MAX, "V03", e.loc, || "나누는 수".into());
                }
                self.emit(match op {
                    Op::Add => I::Add(to, a, b),
                    Op::Sub => I::Sub(to, a, b),
                    Op::Mul => I::Mul(to, a, b),
                    Op::Div => I::Div(to, a, b),
                    Op::Mod => I::Mod(to, a, b),
                    Op::Eq => I::Eq(to, a, b),
                    Op::Ne => I::Ne(to, a, b),
                    Op::Lt => I::Lt(to, a, b),
                    Op::Le => I::Le(to, a, b),
                    Op::Gt => I::Lt(to, b, a),
                    _ => I::Le(to, b, a),
                });
            }
            K::Rand(a, b) => {
                let (a, b) = (self.val(a), self.val(b));
                if self.checked {
                    let t = self.tmp();
                    self.emit(I::Le(t, a, b));
                    let s = self.site("V05", e.loc, "rand 범위".into());
                    self.emit(I::Check(t, s));
                }
                self.emit(I::Rand(to, a, b));
            }
            K::Call(f, args) => {
                let regs = self.c.funcs[self.fns[*f]].regs;
                let base = self.next;
                for a in args {
                    let r = self.tmp();
                    self.ev(a, r);
                }
                if args.is_empty() {
                    self.tmp();
                }
                self.max = self.max.max(base + regs);
                self.c.calls.push((self.here(), e.loc));
                self.emit(I::Call(self.fns[*f] as u32, base));
                self.cost += self.fn_cost[*f];
                self.emit(I::Mov(to, base));
            }
            K::Agg(a) => {
                let t = self.tmp();
                self.emit(I::Const(t, (a.how == How::All) as i64));
                let one = |g: &mut Self| match a.how {
                    How::Any | How::All => {
                        g.ev(&a.body, t);
                        Some(g.emit(if a.how == How::Any { I::Jnz(t, 0) } else { I::Jz(t, 0) }))
                    }
                    How::Count | How::Sum => {
                        let x = g.val(&a.body);
                        g.emit(I::Add(t, t, x));
                        None
                    }
                };
                match a.over {
                    Over::Pool(q) => self.each(q, a.slot, one),
                    Over::Range(lo, hi) => {
                        self.bnd[a.slot] = (lo as i128, hi as i128);
                        self.span(lo, hi, a.slot, one);
                    }
                }
                self.emit(I::Mov(to, t));
            }
            K::Old(a) => {
                let k = std::mem::replace(&mut self.in_old, true);
                self.ev(a, to);
                self.in_old = k;
            }
        }
    }

    fn block(&mut self, b: &'a [St]) {
        for s in b {
            let keep = self.next;
            let kind = match &s.k {
                S::If(..) | S::Match(..) => Wrap::When,
                S::ForPool { slot, .. } => Wrap::Each(*slot as Reg),
                _ => Wrap::Plain,
            };
            self.line(s.loc, kind);
            self.stmt(s);
            self.next = keep;
        }
    }

    fn line(&mut self, loc: Loc, kind: Wrap) {
        self.c.lines.push(Line { at: self.here(), loc, up: self.up, kind });
    }
    /// 방금 적은 줄에 싸인 문장들
    fn inner(&mut self, line: usize, b: &'a [St]) {
        let up = self.up.replace(line as u32);
        self.block(b);
        self.up = up;
    }
    /// 그 줄의 조건이 거짓일 때의 문장들
    fn other(&mut self, loc: Loc, b: &'a [St]) {
        self.line(loc, Wrap::Else);
        self.inner(self.c.lines.len() - 1, b);
    }

    fn ranged(&mut self, e: &E, t: &Ty, loc: Loc, name: &str) -> Reg {
        let r = self.val(e);
        if t.kind == Kind::Int {
            self.within(r, t.lo, t.hi, "V01", loc, || format!("`{name}` 범위"));
        }
        r
    }

    fn stmt(&mut self, s: &'a St) {
        let loc = s.loc;
        let line = self.c.lines.len() - 1;
        match &s.k {
            S::Let(slot, ty, e) => {
                let b = bounds(self.p, e, &self.bnd, self.locals);
                self.ev(e, *slot as Reg);
                match ty {
                    Some(t) if t.kind == Kind::Int => {
                        let n = &self.locals[*slot].name;
                        self.within(*slot as Reg, t.lo, t.hi, "V01", loc, || format!("`{n}` 범위"));
                    }
                    Some(_) => {}
                    None => self.bnd[*slot] = b,
                }
            }
            S::SetLocal(slot, e) => {
                let l = &self.locals[*slot];
                let r = self.ranged(e, &l.ty.unwrap(), loc, &l.name);
                self.emit(I::Mov(*slot as Reg, r));
            }
            S::SetState(i, e) => {
                let d = &self.p.states[*i];
                let r = self.ranged(e, &d.ty, loc, &d.name);
                self.emit(I::Store(STATE + *i as u32, r));
            }
            S::SetField(slot, f, e) => {
                let d = &self.p.pools[self.locals[*slot].pool.unwrap()].fields[*f];
                let r = self.ranged(e, &d.1, loc, &d.0);
                self.emit(I::StoreF(*slot as Reg, *f as u16 + 1, r));
            }
            S::SetArr(a, i, e) => {
                let d = &self.p.arrays[*a];
                let i = self.index(i, d.init.len() as i64, &d.name);
                let r = self.ranged(e, &d.ty, loc, &d.name);
                self.emit(I::StoreAt(self.arr[*a], i, r));
            }
            S::Fill(a, e) => {
                let d = &self.p.arrays[*a];
                let r = self.ranged(e, &d.ty, loc, &d.name);
                self.emit(I::Fill(self.arr[*a], d.init.len() as u32, r));
                self.cost += d.init.len() as u64 / 4;
            }
            S::If(c, a, b) => {
                let r = self.val(c);
                let j = self.emit(I::Jz(r, 0));
                let base = self.cost;
                self.inner(line, a);
                if b.is_empty() {
                    self.patch(j);
                    return;
                }
                let k = self.emit(I::Jmp(0));
                let ca = std::mem::replace(&mut self.cost, base);
                self.patch(j);
                self.other(loc, b);
                self.cost = self.cost.max(ca);
                self.patch(k);
            }
            S::Match(e, arms) => {
                let r = self.val(e);
                let (k, t) = (self.tmp(), self.tmp());
                let mut outs = vec![];
                let base = self.cost;
                let mut worst = 0;
                for (vs, b) in arms {
                    let mut hits = vec![];
                    for v in vs {
                        self.emit(I::Const(k, *v));
                        self.emit(I::Eq(t, r, k));
                        hits.push(self.emit(I::Jnz(t, 0)));
                    }
                    let miss = self.emit(I::Jmp(0));
                    hits.into_iter().for_each(|h| self.patch(h));
                    let before = self.cost;
                    self.inner(line, b);
                    worst = worst.max(self.cost - before);
                    self.cost = before;
                    outs.push(self.emit(I::Jmp(0)));
                    self.patch(miss);
                }
                outs.into_iter().for_each(|o| self.patch(o));
                self.cost = self.cost.max(base) + worst;
            }
            S::ForPool { slot, pool, keep, body } => {
                self.each(*pool, *slot, |g| {
                    g.keeps(keep);
                    g.inner(line, body);
                    None
                });
            }
            S::ForRange { slot, lo, hi, keep, body } => {
                let (bl, bh) = (bounds(self.p, lo, &self.bnd, self.locals), bounds(self.p, hi, &self.bnd, self.locals));
                let turns = (bh.1 - bl.0 + 1).max(0) as u64;
                self.bnd[*slot] = (bl.0, bh.1);
                let (i, end, t, one) = (*slot as Reg, self.tmp(), self.tmp(), self.tmp());
                self.ev(lo, i);
                self.ev(hi, end);
                self.emit(I::Const(one, 1));
                let before = self.cost;
                let top = self.here();
                self.emit(I::Le(t, i, end));
                let out = self.emit(I::Jz(t, 0));
                self.keeps(keep);
                self.inner(line, body);
                self.emit(I::Add(i, i, one));
                self.emit(I::Jmp(top));
                self.patch(out);
                self.cost = before + (self.cost - before).saturating_mul(turns);
            }
            S::Spawn(q, vals, els) => {
                let d = &self.p.pools[*q];
                let l = self.c.pools[*q].clone();
                let rs: Vec<Reg> = vals.iter().zip(&d.fields).map(|(e, f)| self.ranged(e, &f.1, e.loc, &f.0)).collect();
                let (a, t) = (self.tmp(), self.tmp());
                self.emit(I::Alloc(a, *q as u16));
                self.cost += l.cap as u64;
                self.emit(I::Const(t, 0));
                self.emit(I::Lt(t, a, t));
                let full = self.emit(I::Jnz(t, 0));
                for (i, r) in rs.iter().enumerate() {
                    self.emit(I::StoreF(a, i as u16 + 1, *r));
                }
                let k = self.emit(I::Jmp(0));
                self.patch(full);
                self.other(loc, els);
                self.patch(k);
            }
            S::Kill(slot) => {
                let q = self.locals[*slot].pool.unwrap();
                let l = self.c.pools[q].clone();
                let (t, one) = (self.tmp(), self.tmp());
                if self.checked {
                    let n = &self.locals[*slot].name;
                    let s = self.site("V06", loc, format!("`{n}` 이(가) 이미 죽어 있음"));
                    self.emit(I::LoadF(t, *slot as Reg, 0));
                    self.emit(I::Check(t, s));
                }
                self.emit(I::Const(t, 0));
                self.emit(I::StoreF(*slot as Reg, 0, t));
                self.emit(I::Const(one, 1));
                self.emit(I::Load(t, l.count));
                self.emit(I::Sub(t, t, one));
                self.emit(I::Store(l.count, t));
            }
            S::Clear(q) => {
                self.emit(I::Clear(*q as u16));
                self.cost += self.p.pools[*q].cap as u64;
            }
            S::Assert(e) => self.check(e, "V09", loc, || "assert".into()),
            S::Assume(e, why) => self.check(e, "A01", loc, || format!("assume 이 거짓임: {why}")),
            S::Do(a, args) => {
                let regs = self.c.funcs[self.acts[*a]].regs;
                let base = self.next;
                for x in args {
                    let r = self.tmp();
                    self.ev(x, r);
                }
                self.max = self.max.max(base + regs);
                self.c.calls.push((self.here(), s.loc));
                self.emit(I::Call(self.acts[*a] as u32, base));
                self.cost += self.act_cost[*a];
            }
            S::Play(i, None) => drop(self.emit(I::Play(*i as u16))),
            S::Play(i, Some(at)) => {
                let r = self.val(at);
                self.emit(I::PlayAt(*i as u16, r));
            }
            S::Music(i) => drop(self.emit(I::Music(i.map_or(u16::MAX, |i| i as u16)))),
            S::Draw(d, es, parts) => {
                for x in parts {
                    match x {
                        Part::Lit(s) => {
                            self.c.strings.push(s.clone());
                            let i = self.c.strings.len() as u32 - 1;
                            self.emit(I::TextLit(i));
                        }
                        Part::Num(e) => {
                            let r = self.val(e);
                            self.emit(I::TextNum(r));
                        }
                    }
                }
                let base = self.next;
                for x in es {
                    let r = self.tmp();
                    self.ev(x, r);
                }
                self.emit(I::Draw(*d, base));
                self.cost += 60; // 그리기 한 번의 대략적인 무게
                if let Draw::Tiles(i) = d {
                    self.cost += self.c.layers[*i].most(self.p.w, self.p.h) * 20;
                }
            }
            S::Scope(Scope::Made, _, body) => self.inner(line, body),
            S::Scope(s, es, body) => {
                let base = self.next;
                for x in es {
                    let r = self.tmp();
                    self.ev(x, r);
                }
                self.emit(I::Begin(*s, base));
                self.next = base;
                self.inner(line, body);
                self.emit(I::End);
            }
        }
    }

    fn keeps(&mut self, keep: &[E]) {
        for k in keep {
            self.check(k, "V13", k.loc, || "keep".into());
        }
    }
}
