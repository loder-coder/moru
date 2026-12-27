//! 보이는 것들의 문법: 정렬, 카메라, 타일, 애니메이션.
//! 쓰는 쪽은 뜻만 적고, 여기서 이미 있는 문장으로 풀어 쓴다. 증명기는 푼 것을 그대로 본다.
//!
//! 엔진이 가진 값(카메라의 자리, 재생의 장)은 점이 든 이름의 상태(`view.x`, `look.frame`)다. 게임이 지을 수 없는 이름이라 섞이지 않는다.

use super::*;

/// 카메라가 갈 수 있는 가장 먼 자리
const FAR: i64 = 1 << 24;
/// 흔들림의 가장 큰 크기 (점)
const SHAKE: i64 = 64;
/// 흔들림 표의 길이
const NOISE: i64 = 64;

/// 재생을 갖는 것: state, 또는 풀 원소(지역 슬롯)의 필드. 재생의 칸들은 바로 뒤에 붙어 있다
#[derive(Clone, Copy)]
pub(super) enum Held {
    State(usize),
    Field(usize, usize),
}
impl Held {
    pub(super) fn of(e: &E) -> Option<Held> {
        match e.k {
            K::State(i) => Some(Held::State(i)),
            K::Field(slot, f) => Some(Held::Field(slot, f)),
            _ => None,
        }
    }
    fn get(self, part: usize, loc: Loc) -> E {
        let k = match self {
            Held::State(i) => K::State(i + part),
            Held::Field(slot, f) => K::Field(slot, f + part),
        };
        E { k, kind: Kind::Int, loc }
    }
    fn set(self, part: usize, e: E, loc: Loc) -> St {
        let k = match self {
            Held::State(i) => S::SetState(i + part, e),
            Held::Field(slot, f) => S::SetField(slot, f + part, e),
        };
        St { k, loc }
    }
}
// 재생의 칸들. 뒤의 셋은 쓰는 게임에만 있다 (Ck::spot)
const FRAME: usize = 1;
const CLOCK: usize = 2;
/// 이번 틱의 소식: 0 없음, 1 다음 장, 2 처음으로 돌아옴, 3 끝남, 4 끝난 채로 있음
const NEWS: usize = 3;
/// 가장 빠른 재생 (퍼센트)
const FAST: i64 = 400;
/// 반짝임과 깜빡임, 한 장이 머무는 가장 긴 틱
const LONG: i64 = 3600;

/// 재생의 칸이 처음에 갖는 값
pub(super) fn fresh(part: &str) -> i64 {
    if part.ends_with(".speed") {
        100
    } else {
        0
    }
}

const FIELDS: &str = "follow: (x, y), at: (x, y), bounds: (x, y, 폭, 높이), dead: (폭, 높이), speed: 점, ease: 수, snap: 조건, shake: 점, window: (x, y, 폭, 높이)";

// 엔진이 쓰는 식을 짧게 적는 것들
fn num(n: i64, loc: Loc) -> E {
    lit(n, Kind::Int, loc)
}
fn op(o: Op, a: E, b: E) -> E {
    let kind = if matches!(o, Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Mod) { Kind::Int } else { Kind::Bool };
    let loc = a.loc;
    E { k: K::Bin(o, a.into(), b.into()), kind, loc }
}
fn when(c: E, a: E, b: E) -> E {
    let (kind, loc) = (a.kind, c.loc);
    E { k: K::If(c.into(), a.into(), b.into()), kind, loc }
}
/// a 를 lo 와 hi 사이로
fn clamp(a: E, lo: E, hi: E) -> E {
    let loc = a.loc;
    let e = |k| E { k, kind: Kind::Int, loc };
    e(K::Min(e(K::Max(a.into(), lo.into())).into(), hi.into()))
}

impl Ck<'_> {
    /// 여기서 그리기 묶음을 열 수 있는가
    fn may_open(&mut self, cx: &Cx, name: &str, loc: Loc) {
        if cx.mode != Mode::Draw {
            self.err("E019", loc, format!("`{name}` 은(는) draw 안에서만 쓴다"));
        }
    }

    /// 묶음을 열고 안의 문장들을 읽는다
    fn within(&mut self, cx: &mut Cx, s: Scope, vals: Vec<E>, body: &[Stm], loc: Loc) -> Option<St> {
        cx.scopes.push(s);
        let body = self.block(cx, body);
        cx.scopes.pop();
        Some(St { k: S::Scope(s, vals, body), loc })
    }

    pub(super) fn scope(&mut self, cx: &mut Cx, s: Scope, vals: &[Ex], body: &[Stm], loc: Loc) -> Option<St> {
        let name = match s {
            Scope::Sorted => "sorted",
            Scope::Depth => "depth",
            Scope::Flash => "flash",
            _ => "layer",
        };
        self.may_open(cx, name, loc);
        let inside = cx.scopes.contains(&Scope::Sorted);
        if s == Scope::Sorted && inside {
            self.err("E019", loc, "sorted 안에 sorted 를 쓸 수 없음").hint = "sorted 하나가 안의 모든 그림을 한 줄로 세운다. 언제나 위에 와야 하는 것은 `layer 1 { }` 로 묶는다".into();
        }
        if matches!(s, Scope::Depth | Scope::Layer) && !inside {
            self.err("E019", loc, format!("`{name}` 은(는) sorted 안에서만 쓴다")).hint = "sorted 밖에서는 뒤에 그린 것이 위에 온다".into();
        }
        // flash 의 둘째는 조건이다
        let vals = vals.iter().enumerate().map(|(i, e)| self.want(cx, e, [Kind::Int, Kind::Bool][i], name)).collect();
        self.within(cx, s, vals, body, loc)
    }

    // ── 카메라 ──

    pub(super) fn camera(&mut self, c: &CameraX, loc: Loc) {
        let at = self.p.states.len();
        let shakes = c.fields.iter().any(|f| f.0 == "shake");
        self.declare(&c.name, Sym::Camera(self.p.cameras.len()), loc);
        self.p.cameras.push(CameraD { name: c.name.clone(), at, shakes, window: [0; 4], text: c.text.clone() });
        let mut slots = vec![("x", -FAR, FAR), ("y", -FAR, FAR)];
        if shakes {
            slots.extend([("shake_x", -SHAKE, SHAKE), ("shake_y", -SHAKE, SHAKE), ("time", 0, NOISE - 1)]);
        }
        for (n, lo, hi) in slots {
            self.p.states.push(StateD { name: format!("{}.{n}", c.name), ty: Ty { kind: Kind::Int, lo, hi }, init: 0, saved: false });
        }
        for (i, (k, l, v)) in c.fields.iter().enumerate() {
            let sizes: &[usize] = match k.as_str() {
                "follow" | "at" => &[2],
                "bounds" | "window" => &[4],
                "dead" | "speed" | "ease" => &[1, 2],
                "snap" | "shake" => &[1],
                _ => &[],
            };
            if c.fields[..i].iter().any(|f| f.0 == *k) {
                self.err("E011", *l, format!("`{k}` 이(가) 두 번 나옴"));
            } else if !sizes.contains(&v.len()) {
                self.err("E010", *l, format!("camera 에 `{k}` 을(를) 이렇게 쓸 수 없음")).hint = FIELDS.into();
            }
        }
        if !c.fields.iter().any(|f| f.0 == "follow") {
            self.err("E010", loc, "camera 에 follow 가 없음").hint = "follow: (x, y) 는 따라갈 세계의 점이다. 한 축만 따라가려면 다른 축에 상수를 적는다".into();
        }
    }

    /// 화면에서 보이는 자리. 화면의 크기를 알아야 하므로 모든 선언을 읽은 뒤에 정한다
    pub(super) fn window(&mut self, i: usize, c: &CameraX) {
        let (w, h) = (self.p.w, self.p.h);
        let mut at = [0, 0, w, h];
        if let Some((_, l, v)) = c.fields.iter().find(|f| f.0 == "window" && f.2.len() == 4) {
            at = [0, 1, 2, 3].map(|i| self.konst(&v[i]));
            let inside = |a: i64, n: i64, most: i64| a >= 0 && n >= 1 && a <= most && n <= most - a;
            if !inside(at[0], at[2], w) || !inside(at[1], at[3], h) {
                self.err("E013", *l, format!("window 가 화면({w}x{h}) 밖으로 나감"));
                return;
            }
        }
        if let Some(c) = self.p.cameras.get_mut(i) {
            c.window = at.map(|n| n as i16);
        }
    }

    /// 식의 값을 이름 하나에 담아 두 번 계산하지 않게 한다
    fn hold(&mut self, cx: &mut Cx, out: &mut Vec<St>, name: String, e: E) -> E {
        if matches!(e.k, K::Lit(_)) {
            return e;
        }
        let (kind, loc) = (e.kind, e.loc);
        cx.locals.push(Local { name, ty: Some(Ty { kind, lo: 0, hi: 0 }), pool: None });
        cx.mutable.push(false);
        let slot = cx.locals.len() - 1;
        out.push(St { k: S::Let(slot, None, e), loc });
        E { k: K::Local(slot), kind, loc }
    }

    /// 카메라 하나가 갈 자리. `settle` 이면 가는 길 없이 바로 그 자리로
    fn steer(&mut self, cx: &mut Cx, i: usize, c: &CameraX, loc: Loc, settle: bool) -> Vec<St> {
        let mut out = vec![];
        let d = self.p.cameras[i].clone();
        let state = |n: usize| E { k: K::State(d.at + n), kind: Kind::Int, loc };
        let set = |n: usize, e: E| St { k: S::SetState(d.at + n, e), loc };
        let mut read = |ck: &mut Self, cx: &mut Cx, k: &str, kind: Kind| -> Option<Vec<E>> {
            let (_, _, v) = c.fields.iter().find(|f| f.0 == k)?;
            let v: Vec<E> = v.iter().map(|e| ck.want(cx, e, kind, k)).collect();
            Some(v.into_iter().enumerate().map(|(n, e)| ck.hold(cx, &mut out, format!("{}.{k}.{n}", c.name), e)).collect())
        };
        let each = |v: &Vec<E>, axis: usize| v[axis.min(v.len() - 1)].clone();
        let Some(follow) = read(self, cx, "follow", Kind::Int) else { return vec![] };
        let at = read(self, cx, "at", Kind::Int).unwrap_or(vec![num(d.window[2] as i64 / 2, loc), num(d.window[3] as i64 / 2, loc)]);
        let bounds = read(self, cx, "bounds", Kind::Int);
        let shake = read(self, cx, "shake", Kind::Int);
        let (mut dead, mut speed, mut snap) = (None, None, None);
        if !settle {
            dead = read(self, cx, "dead", Kind::Int);
            speed = read(self, cx, "speed", Kind::Int);
            snap = read(self, cx, "snap", Kind::Bool);
        }
        let mut ease = [1, 1];
        if let Some((_, l, v)) = c.fields.iter().find(|f| f.0 == "ease") {
            ease = [0, 1].map(|a| self.konst(&v[a.min(v.len() - 1)]));
            if ease.iter().any(|n| !(1..=1024).contains(n)) {
                self.err("E013", *l, "ease: 1~1024. 한 틱에 남은 거리의 1/ease 만큼 간다");
                return vec![];
            }
        }
        for axis in 0..2 {
            let name = |k: &str| format!("{}.{k}.{axis}", c.name);
            let size = num(d.window[2 + axis] as i64, loc);
            let cam = state(axis);
            let want = self.hold(cx, &mut out, name("want"), op(Op::Sub, each(&follow, axis), each(&at, axis)));
            // 세계의 끝에서 멈춘다. 세계가 창보다 작으면 가운데에 둔다
            let fit = |e: E| match &bounds {
                None => e,
                Some(b) => {
                    let (lo, spare) = (b[axis].clone(), op(Op::Sub, b[axis + 2].clone(), size.clone()));
                    let inside = clamp(e, lo.clone(), op(Op::Add, lo.clone(), spare.clone()));
                    when(op(Op::Ge, spare.clone(), num(0, loc)), inside, op(Op::Add, lo, op(Op::Div, spare, num(2, loc))))
                }
            };
            let there = fit(want.clone());
            let next = if settle {
                there
            } else {
                let near = match &dead {
                    None => want,
                    Some(v) => {
                        let half = op(Op::Div, each(v, axis), num(2, loc));
                        clamp(cam.clone(), op(Op::Sub, want.clone(), half.clone()), op(Op::Add, want, half))
                    }
                };
                let mut go = fit(near);
                if ease[axis] > 1 || speed.is_some() {
                    let gap = self.hold(cx, &mut out, name("gap"), op(Op::Sub, go, cam.clone()));
                    let mut step = gap.clone();
                    if ease[axis] > 1 {
                        // 올림으로 나누어 끝까지 간다
                        let (n, up) = (num(ease[axis], loc), num(ease[axis] - 1, loc));
                        let part = |e: E| op(Op::Div, op(Op::Add, e, up.clone()), n.clone());
                        let back = |e: E| op(Op::Sub, num(0, loc), e);
                        step = when(op(Op::Ge, gap.clone(), num(0, loc)), part(gap.clone()), back(part(back(gap))));
                    }
                    if let Some(v) = &speed {
                        let most = self.hold(cx, &mut out, name("speed"), clamp(each(v, axis), num(0, loc), num(FAR, loc)));
                        step = clamp(step, op(Op::Sub, num(0, loc), most.clone()), most);
                    }
                    go = op(Op::Add, cam, step);
                }
                match &snap {
                    Some(v) => when(v[0].clone(), there, go),
                    None => go,
                }
            };
            out.push(set(axis, clamp(next, num(-FAR, loc), num(FAR, loc))));
        }
        if let Some(v) = shake {
            let size = self.hold(cx, &mut out, format!("{}.shake", c.name), clamp(v[0].clone(), num(0, loc), num(SHAKE, loc)));
            let next = if settle { num(0, loc) } else { op(Op::Mod, op(Op::Add, state(4), num(1, loc)), num(NOISE, loc)) };
            out.push(set(4, next));
            for axis in 0..2 {
                let noise = E { k: K::Arr(self.noise(axis), state(4).into()), kind: Kind::Int, loc };
                let half = num(NOISE / 2, loc);
                let e = op(Op::Div, op(Op::Add, op(Op::Mul, size.clone(), noise), half), num(NOISE, loc));
                out.push(set(2 + axis, clamp(e, num(-SHAKE, loc), num(SHAKE, loc))));
            }
        }
        out
    }

    /// 흔들림의 모양: -64~64 의 표. 난수를 쓰지 않으므로 게임의 rand 순서를 건드리지 않는다
    fn noise(&mut self, axis: usize) -> usize {
        let name = format!("(noise.{axis})");
        if let Some(i) = self.p.arrays.iter().position(|a| a.name == name) {
            return i;
        }
        let mut r = crate::sim::Rng(axis as u64 + 1);
        // 가로는 틱마다 반대쪽으로 튀어 흔들림이 또렷하고, 세로는 아무 쪽으로나
        let side = |i: i64, r: &mut crate::sim::Rng| if axis == 0 { 1 - i % 2 * 2 } else { 1 - r.below(2) as i64 * 2 };
        let init: Vec<i64> = (0..NOISE).map(|i| side(i, &mut r) * (NOISE / 2 + r.below(NOISE as u64 / 2 + 1) as i64)).collect();
        self.p.arrays.push(ArrD { name, ty: Ty { kind: Kind::Int, lo: -NOISE, hi: NOISE }, init, konst: true });
        self.p.arrays.len() - 1
    }

    /// 카메라를 움직이는 system 하나. 켠 직후에 자리를 잡는 일은 start 의 끝에 붙인다
    pub(super) fn follow(&mut self, cameras: &[(&CameraX, Loc)], start: Option<&mut Cx>) -> Option<SysD> {
        let loc = cameras.first()?.1;
        let before = self.errs.len();
        let all = |ck: &mut Self, cx: &mut Cx, settle: bool| -> Vec<St> {
            let one = |(i, c): (usize, &(&CameraX, Loc))| St { k: S::Scope(Scope::Made, vec![], ck.steer(cx, i, c.0, c.1, settle)), loc: c.1 };
            cameras.iter().enumerate().map(one).collect()
        };
        let mut cx = Cx::new(Mode::Draw);
        let stmts = all(self, &mut cx, true);
        self.p.settle = Body { locals: cx.locals, stmts };
        if self.errs.len() > before {
            return None; // 같은 식을 세 번 읽으므로 오류는 한 번만
        }
        let mut own = Cx::new(Mode::Draw);
        let cx = start.unwrap_or(&mut own);
        let stmts = all(self, cx, true);
        self.p.start.stmts.extend(stmts);
        self.p.start.locals.clone_from(&cx.locals);
        let mut cx = Cx::new(Mode::Draw);
        let stmts = all(self, &mut cx, false);
        Some(SysD { name: "(camera)".into(), body: Body { locals: cx.locals, stmts }, loc })
    }

    /// `view.x`, `view.y`: 화면의 왼쪽 위에 있는 세계의 자리
    pub(super) fn camera_at(&mut self, cx: &Cx, a: &str, b: &str, loc: Loc) -> E {
        let Some(Sym::Camera(i)) = self.syms.get(a).copied() else { unreachable!() };
        let Some(n) = ["x", "y"].iter().position(|k| *k == b) else {
            self.err("E010", loc, format!("camera 에 `{b}` 이(가) 없음")).hint = format!("{a}.x, {a}.y 는 화면의 왼쪽 위에 있는 세계의 자리");
            return lit(0, Kind::Bad, loc);
        };
        if cx.mode == Mode::Pure && !cx.scenario {
            self.err("E019", loc, "카메라의 자리는 fn 과 규칙에서 읽을 수 없음").hint = "카메라는 모든 system 이 끝난 뒤에야 움직인다. 규칙은 게임의 상태로 적고, fn 에는 인자로 넘긴다".into();
        }
        E { k: K::State(self.p.cameras[i].at + n), kind: Kind::Int, loc }
    }

    pub(super) fn view(&mut self, cx: &mut Cx, name: &str, by: &[(Ex, Ex)], body: &[Stm], loc: Loc) -> Option<St> {
        self.may_open(cx, &format!("in {name}"), loc);
        let Some(Sym::Camera(i)) = self.syms.get(name).copied() else {
            if self.syms.contains_key(name) {
                self.err("E016", loc, format!("`{name}` 은(는) camera 가 아님"));
            } else {
                self.unknown(name, loc, Some(cx));
            }
            return None;
        };
        if cx.scopes.iter().any(|s| matches!(s, Scope::View(_))) {
            self.err("E019", loc, "`in 카메라` 안에 `in 카메라` 를 쓸 수 없음").hint = "좌표는 한 카메라로만 옮긴다. 따로 나란히 쓴다".into();
        }
        let c = self.p.cameras[i].clone();
        let mut by: Vec<(i64, i64)> = by.iter().map(|(a, b)| (self.konst(a), self.konst(b))).collect();
        if by.iter().any(|(a, b)| !(0..=64).contains(a) || !(1..=64).contains(b)) {
            self.err("E013", loc, "by 는 0~64 / 1~64").hint = "`by 1/2` 는 절반만 움직이는 먼 배경, `by 0` 은 움직이지 않는 하늘, `by 3/2` 는 가까운 것".into();
            by.clear();
        }
        let from = [0, 1].map(|axis| {
            let state = |n: usize| E { k: K::State(c.at + n), kind: Kind::Int, loc };
            let at = if c.shakes { op(Op::Add, state(axis), state(2 + axis)) } else { state(axis) };
            match by.get(axis).or(by.last()) {
                Some((a, b)) if a != b => op(Op::Div, op(Op::Mul, at, num(*a, loc)), num(*b, loc)),
                _ => at,
            }
        });
        self.within(cx, Scope::View(c.window), from.into(), body, loc)
    }

    // ── 타일 ──

    pub(super) fn layer(&mut self, t: &TilesX, loc: Loc) {
        let before = self.errs.len();
        self.declare(&t.name, Sym::Layer(self.p.layers.len()), loc);
        let (grid, w, h, kind) = match (self.syms.get(&t.grid.0).copied(), &t.wide) {
            (Some(Sym::Map(i)), None) => (Grid::Map(i), self.p.maps[i].w, self.p.maps[i].h, Kind::Int),
            (Some(Sym::Map(_)), Some(e)) => {
                self.err("E015", e.loc, "map 에는 wide 를 쓰지 않는다. 폭을 이미 안다");
                return;
            }
            (Some(Sym::Array(i)), Some(e)) => {
                let (w, n) = (self.konst(e), self.p.arrays[i].init.len() as i64);
                if w < 1 || n % w != 0 {
                    self.err("E013", e.loc, format!("칸이 {n}개인 배열을 {w}칸씩 줄로 나눌 수 없음"));
                    return;
                }
                (Grid::Array(i), w, n / w, self.p.arrays[i].ty.kind)
            }
            (Some(Sym::Array(_)), None) => return self.err("E015", t.grid.1, "배열에는 한 줄의 칸 수가 필요함").hint = format!("tiles {} = {} wide 10 size 16 {{ .. }}", t.name, t.grid.0),
            (None, _) => return self.unknown(&t.grid.0, t.grid.1, None),
            _ => return self.err("E016", t.grid.1, format!("`{}` 은(는) map 이나 array 가 아님", t.grid.0)).hint = "tiles 이름 = 맵 size 16 { '#' = 그림 }".into(),
        };
        if t.right.len() != 2 || t.down.len() != 2 {
            return self.err("E015", loc, "right 와 down 에는 (x, y) 를 적는다").hint = "right (16, 8) down (-16, 8) 은 마름모 칸이다".into();
        }
        let [right, down] = [&t.right, &t.down].map(|v| [self.konst(&v[0]), self.konst(&v[1])]);
        let area = right[0].saturating_mul(down[1]).saturating_sub(right[1].saturating_mul(down[0]));
        let square = right[1] == 0 && down[0] == 0;
        if [right, down].concat().iter().any(|n| n.abs() > 1024) || area == 0 || square && (right[0] < 1 || down[1] < 1) {
            self.err("E013", loc, "칸의 크기는 1~1024 점이고, right 와 down 은 서로 다른 방향이어야 함");
            return;
        }
        let mut kinds: Vec<TileD> = vec![];
        for (keys, pics, solid) in &t.kinds {
            let pics: Vec<Pic> = pics.iter().filter_map(|(x, l)| self.pic(x, *l, square)).collect();
            for k in keys {
                let mut cx = Cx::new(Mode::Pure);
                let e = self.want(&mut cx, k, kind, "칸의 값");
                let K::Lit(id) = e.k else {
                    self.err("E012", k.loc, "칸은 글자나 상수로 적는다").hint = "'#' 처럼 맵의 글자, 또는 배열에 든 값".into();
                    continue;
                };
                if kinds.iter().any(|x| x.id == id) {
                    self.err("E011", k.loc, "같은 칸이 두 번 나옴").hint = "한 칸에 그림을 겹치려면 tiles 를 하나 더 만든다".into();
                }
                kinds.push(TileD { id, pics: pics.clone(), solid: *solid });
            }
        }
        let ids = || kinds.iter().map(|k| k.id);
        if ids().max().zip(ids().min()).is_some_and(|(a, b)| a - b >= 65536 && matches!(grid, Grid::Array(_))) {
            self.err("E013", loc, "칸의 값은 서로 65536 안에 있어야 함");
        }
        if kinds.is_empty() && self.errs.len() == before {
            self.err("E013", loc, "빈 tiles").hint = "'#' = 그림".into();
        }
        self.p.layers.push(LayerD { name: t.name.clone(), grid, w, h, right, down, kinds, text: t.text.clone() });
    }

    fn pic(&mut self, x: &PicX, loc: Loc, square: bool) -> Option<Pic> {
        match x {
            PicX::Name(n) => match self.syms.get(n) {
                Some(Sym::Sprite(i)) => Some(Pic::Sprite(*i)),
                Some(_) => {
                    self.err("E016", loc, format!("`{n}` 은(는) sprite 가 아님"));
                    None
                }
                None => {
                    self.unknown(n, loc, None);
                    None
                }
            },
            PicX::Color(_) if !square => {
                self.err("E015", loc, "색으로 채우는 것은 네모 칸에서만 된다").hint = "마름모 칸에는 스프라이트를 쓴다".into();
                None
            }
            PicX::Color(c) => {
                let v = color(c);
                if v.is_none() {
                    self.err("E018", loc, format!("모르는 색 #{c}"));
                }
                v.map(Pic::Color)
            }
        }
    }

    /// `solid(층, x, y)` 또는 `solid(층, x, y, 폭, 높이)`: 세계의 그 점이나 네모가 막힌 칸에 닿는가. 맵 밖은 막혀 있다
    pub(super) fn solid(&mut self, cx: &mut Cx, args: &[Ex], loc: Loc) -> E {
        const SIG: &str = "solid(타일층, x, y) 또는 solid(타일층, x, y, 폭, 높이). 폭과 높이는 상수";
        let bad = lit(0, Kind::Bad, loc);
        let (Some(Ex { k: X::Name(n), .. }), 3 | 5) = (args.first(), args.len()) else {
            self.err("E015", loc, "solid 의 인자가 맞지 않음").hint = SIG.into();
            return bad;
        };
        let Some(Sym::Layer(i)) = self.syms.get(n).copied() else {
            self.err("E016", loc, format!("`{n}` 은(는) tiles 가 아님")).hint = SIG.into();
            return bad;
        };
        let Some(d) = self.p.layers.get(i).cloned() else { return bad };
        if !d.square() {
            self.err("E015", loc, "solid 는 네모 칸에서만 쓴다").hint = "마름모로 그리는 것은 보이는 모양일 뿐이다. 부딪힘은 세계의 격자(맵)에서 판단한다: level[x / T, y / T] == '#'".into();
            return bad;
        }
        // 인자를 여러 번 쓰므로 rand 는 안 된다
        let keep = std::mem::replace(&mut cx.rand_ok, false);
        let (x, y) = (self.want(cx, &args[1], Kind::Int, "solid"), self.want(cx, &args[2], Kind::Int, "solid"));
        cx.rand_ok = keep;
        let (tw, th) = (d.right[0], d.down[1]);
        let mut size = [1, 1];
        if args.len() == 5 {
            size = [self.konst(&args[3]), self.konst(&args[4])];
            if size[0] < 1 || size[1] < 1 || size[0] > tw * 8 || size[1] > th * 8 {
                self.err("E013", loc, "solid 의 폭과 높이는 1점에서 8칸까지");
                return bad;
            }
        }
        // 네모가 닿는 칸을 빠짐없이 보려면 칸의 크기마다 한 점과 마지막 점이면 된다
        let dots = |n: i64, step: i64| (0..n).step_by(step as usize).chain([n - 1]).collect::<BTreeSet<i64>>();
        let plus = |e: &E, n: i64| if n == 0 { e.clone() } else { op(Op::Add, e.clone(), num(n, loc)) };
        let either = |a: E, b: E| op(Op::Or, a, b);
        // 밖으로 나갔는가는 네모의 끝점으로 한 번만 본다. or 는 앞이 참이면 뒤를 계산하지 않는다
        let mut out = op(Op::Lt, x.clone(), num(0, loc));
        out = either(out, op(Op::Lt, y.clone(), num(0, loc)));
        out = either(out, op(Op::Gt, x.clone(), num(d.w * tw - size[0], loc)));
        out = either(out, op(Op::Gt, y.clone(), num(d.h * th - size[1], loc)));
        for dy in dots(size[1], th) {
            for dx in dots(size[0], tw) {
                let (cx, cy) = (op(Op::Div, plus(&x, dx), num(tw, loc)), op(Op::Div, plus(&y, dy), num(th, loc)));
                out = either(out, self.blocked(i, cx, cy, loc));
            }
        }
        out
    }

    /// 칸 하나가 막혔는가
    fn blocked(&mut self, i: usize, x: E, y: E, loc: Loc) -> E {
        let d = self.p.layers[i].clone();
        let walls: Vec<i64> = d.kinds.iter().filter(|k| k.solid).map(|k| k.id).collect();
        match d.grid {
            // 바뀌지 않는 맵이면 막힘만 적은 맵을 하나 만든다. 증명기가 볼 칸의 종류가 둘로 준다
            Grid::Map(m) => {
                let name = format!("{}.solid", d.name);
                let at = self.p.maps.iter().position(|x| x.name == name).unwrap_or_else(|| {
                    let cells = self.p.maps[m].cells.iter().map(|c| walls.contains(c) as i64).collect();
                    self.p.maps.push(MapD { name, w: d.w, h: d.h, cells });
                    self.p.maps.len() - 1
                });
                op(Op::Eq, E { k: K::Map(at, x.into(), y.into()), kind: Kind::Int, loc }, num(1, loc))
            }
            Grid::Array(a) => {
                let kind = self.p.arrays[a].ty.kind;
                let cell = E { k: K::Arr(a, op(Op::Add, op(Op::Mul, y, num(d.w, loc)), x).into()), kind, loc };
                let one = |id: &i64| op(Op::Eq, cell.clone(), lit(*id, kind, loc));
                walls.iter().map(one).reduce(|a, b| op(Op::Or, a, b)).unwrap_or(lit(0, Kind::Bool, loc))
            }
        }
    }

    // ── 애니메이션 ──

    /// 클립의 이름과 길이. 그림은 아직 모른다
    pub(super) fn anim(&mut self, a: &AnimX, loc: Loc) {
        let before = self.errs.len();
        let mut lens: Vec<Vec<i64>> = vec![];
        let mut once: Vec<i64> = vec![];
        for (i, c) in a.clips.iter().enumerate() {
            if a.clips[..i].iter().any(|x| x.name == c.name) {
                self.err("E011", c.loc, format!("`{}` 이(가) 두 번 나옴", c.name));
            }
            let (n, own) = match &c.from {
                FromX::Sprites(v) => (v.len() as i64, None),
                FromX::Strip(_, _, n) => (self.konst(n), None),
                FromX::Flip(of, l) => match a.clips[..i].iter().position(|x| x.name == *of) {
                    Some(j) => (lens[j].len() as i64, Some(j)),
                    None => {
                        self.err("E010", *l, format!("앞에 클립 `{of}` 이(가) 없음")).hint = "flip 은 이 anim 에서 먼저 적은 클립을 좌우로 뒤집는다".into();
                        (1, None)
                    }
                },
            };
            if !(1..=256).contains(&n) {
                self.err("E013", c.loc, "클립은 1~256장");
            }
            let n = n.clamp(1, 256) as usize;
            let every: Vec<i64> = c.every.iter().map(|e| self.konst(e)).collect();
            if every.len() > 1 && every.len() != n {
                self.err("E013", c.loc, format!("장은 {n}개인데 every 는 {}개", every.len())).hint = "every 8 은 모든 장에, every [4, 2, 6] 은 장마다 머무는 틱".into();
            }
            if every.iter().any(|n| !(1..=LONG).contains(n)) {
                self.err("E013", c.loc, format!("every: 1~{LONG} 틱"));
            }
            lens.push(match (&every[..], own) {
                ([], Some(j)) => lens[j].clone(),
                ([], None) => vec![8; n],
                (v, _) => (0..n).map(|k| v[k.min(v.len() - 1)].clamp(1, LONG)).collect(),
            });
            once.push((c.once || own.is_some_and(|j| once[j] == 1)) as i64);
        }
        if a.clips.is_empty() {
            self.err("E013", loc, "빈 anim").hint = "클립을 적는다: idle = [stand]".into();
            (lens, once) = (vec![vec![1]], vec![0]);
        }
        let frames = lens.iter().map(|v| v.len()).max().unwrap();
        if frames * lens.len() > 65536 && self.errs.len() == before {
            self.err("E013", loc, "anim 이 너무 큼: 클립 수 x 가장 긴 클립의 장 수는 65536 까지");
        }
        let mut table = |part: &str, init: Vec<i64>| {
            let ty = Ty { kind: Kind::Int, lo: *init.iter().min().unwrap(), hi: *init.iter().max().unwrap() };
            self.p.arrays.push(ArrD { name: format!("{}.{part}", a.name), ty, init, konst: true });
            self.p.arrays.len() - 1
        };
        let last = table("last", lens.iter().map(|v| v.len() as i64 - 1).collect());
        let once = table("once", once);
        // 짧은 클립의 남는 자리는 마지막 장으로 채운다
        let len = table("len", lens.iter().flat_map(|v| (0..frames).map(|k| v[k.min(v.len() - 1)])).collect());
        let pic = table("pic", vec![0; frames * lens.len()]);
        self.declare(&a.name, Sym::Enum(self.p.enums.len()), loc);
        let most = lens.iter().flatten().copied().max().unwrap();
        self.p.anims.push(AnimD { name: a.name.clone(), of: self.p.enums.len(), w: 1, h: 1, frames: frames as i64, most, pic, len, last, once, text: a.text.clone() });
        self.p.enums.push(EnumD { name: a.name.clone(), variants: a.clips.iter().map(|c| c.name.clone()).collect() });
    }

    /// art/ 의 그림에서 네모를 오려 낸다. 네모가 없으면 전체
    pub(super) fn crop(&mut self, file: &str, cut: &[i64], loc: Loc) -> Option<(i64, i64, Vec<u32>)> {
        let art = self.art;
        let (w, h, px) = match art.get(file) {
            Some(Ok(p)) => p,
            Some(Err(why)) => {
                self.err("E031", loc, format!("art/{file}: {why}")).hint = crate::help::hint("E031").into();
                return None;
            }
            None => {
                let have = art.keys().cloned().collect::<Vec<_>>().join(", ");
                self.err("E031", loc, format!("art/{file} 이(가) 없음")).hint =
                    if have.is_empty() { "그림은 프로젝트의 art/ 폴더에 PNG로 넣는다".into() } else { format!("art/ 에 있는 것: {have}") };
                return None;
            }
        };
        let (x, y, cw, ch) = if let [x, y, cw, ch] = cut[..] { (x, y, cw, ch) } else { (0, 0, *w, *h) };
        if x < 0 || y < 0 || cw < 1 || ch < 1 || x.saturating_add(cw) > *w || y.saturating_add(ch) > *h {
            self.err("E013", loc, format!("cut 이 그림({w}x{h}) 밖으로 나감"));
            return None;
        }
        let rows = (y..y + ch).flat_map(|r| px[(r * w + x) as usize..(r * w + x + cw) as usize].iter().copied());
        Some((cw, ch, rows.collect()))
    }

    /// 스프라이트를 모두 읽은 뒤에 장마다 그림을 넣는다. 한 anim 의 그림은 모두 크기가 같다
    pub(super) fn pictures(&mut self, i: usize, a: &AnimX) {
        let d = self.p.anims[i].clone();
        let mut clips: Vec<Vec<i64>> = vec![];
        let mut size: Option<(i64, i64)> = None;
        for c in &a.clips {
            let mut v: Vec<i64> = vec![];
            match &c.from {
                FromX::Flip(of, _) => {
                    let j = a.clips.iter().position(|x| x.name == *of).filter(|j| *j < clips.len());
                    v.extend(j.iter().flat_map(|j| &clips[*j]).map(|n| n ^ 1));
                }
                FromX::Sprites(names) => {
                    for (n, l) in names {
                        match self.syms.get(n) {
                            Some(Sym::Sprite(s)) => v.push(*s as i64 * 2),
                            Some(_) => drop(self.err("E016", *l, format!("`{n}` 은(는) sprite 가 아님")).code),
                            None => self.unknown(n, *l, None),
                        }
                    }
                }
                FromX::Strip(file, cut, n) => {
                    let cut: Vec<i64> = cut.iter().map(|e| self.konst(e)).collect();
                    for k in 0..self.konst(n).clamp(1, 256) {
                        let Some((w, h, px)) = self.crop(file, &[cut[0].saturating_add(k * cut[2].clamp(0, 1 << 20)), cut[1], cut[2], cut[3]], c.loc) else { break };
                        v.push(self.p.sprites.len() as i64 * 2);
                        self.p.sprites.push(SpriteD { name: format!("{}.{}[{k}]", a.name, c.name), w, h, px });
                    }
                }
            }
            for n in &v {
                let s = &self.p.sprites[*n as usize / 2];
                let (now, name) = ((s.w, s.h), s.name.clone());
                let want = *size.get_or_insert(now);
                if now != want {
                    self.err("E013", c.loc, format!("그림의 크기가 다름: `{name}` 은(는) {}x{}, 이 anim 은 {}x{}", now.0, now.1, want.0, want.1)).hint =
                        "한 anim 의 그림은 모두 같은 크기여야 자리가 흔들리지 않는다. 투명(.)으로 채워 맞춘다".into();
                    break;
                }
            }
            clips.push(v);
        }
        let pics: Vec<i64> = clips.iter().flat_map(|v| (0..d.frames as usize).map(|k| v.get(k).or(v.last()).copied().unwrap_or(0))).collect();
        if pics.len() == self.p.arrays[d.pic].init.len() {
            self.p.arrays[d.pic].ty = Ty { kind: Kind::Int, lo: *pics.iter().min().unwrap(), hi: *pics.iter().max().unwrap() };
            self.p.arrays[d.pic].init = pics;
        }
        (self.p.anims[i].w, self.p.anims[i].h) = size.unwrap_or((1, 1));
    }

    /// 이 종류의 값 뒤에 붙을 재생의 칸들
    pub(super) fn parts(&self, name: &str, k: Kind) -> Vec<(String, Ty)> {
        let Some(a) = self.p.anim(k) else { return vec![] };
        let u = self.p.uses;
        let clock = if u.speed { (a.most * 100).max(FAST) } else { a.most };
        let mut v = vec![("frame", a.frames - 1), ("clock", clock), ("news", 4)];
        v.extend(u.speed.then_some(("speed", FAST)));
        v.extend(u.flash.then_some([("flash", LONG), ("tint", 0xffffff)]).into_iter().flatten());
        v.extend(u.blink.then_some(("blink", LONG)));
        v.into_iter().map(|(n, hi)| (format!("{name}.{n}"), Ty { kind: Kind::Int, lo: 0, hi })).collect()
    }
    /// 쓰는 게임에만 있는 칸의 자리
    fn spot(&self, part: &str) -> usize {
        let u = self.p.uses;
        NEWS + 1
            + match part {
                "speed" => 0,
                "flash" => u.speed as usize,
                "tint" => u.speed as usize + 1,
                _ => u.speed as usize + u.flash as usize * 2,
            }
    }

    /// `look.frame`, `f.look.ended` 처럼 재생에서 읽는 것
    pub(super) fn playing(&mut self, h: Held, k: Kind, name: &str, part: &str, loc: Loc) -> E {
        let Some(a) = self.p.anim(k).cloned() else {
            self.err("E016", loc, format!("`{name}` 은(는) 애니메이션이 아님")).hint = "anim 으로 선언한 이름을 타입으로 가진 state 나 풀의 필드만 재생을 갖는다".into();
            return lit(0, Kind::Bad, loc);
        };
        let news = |o: Op, n: i64| op(o, h.get(NEWS, loc), num(n, loc));
        match part {
            "frame" => h.get(FRAME, loc),
            "fresh" => op(Op::Or, news(Op::Eq, 1), news(Op::Eq, 2)),
            "looped" => news(Op::Eq, 2),
            "ended" | "done" => {
                if self.p.arrays[a.once].ty.hi == 0 {
                    self.err("E010", loc, format!("{} 에는 끝나는 클립이 없어 `{part}` 은(는) 언제나 거짓", a.name)).hint =
                        "한 번만 도는 클립은 끝에 once 를 적는다: slash = [a, b] every 4 once".into();
                }
                news(if part == "ended" { Op::Eq } else { Op::Ge }, 3)
            }
            "speed" if self.p.uses.speed => h.get(self.spot("speed"), loc),
            "speed" => num(100, loc),
            _ => {
                self.err("E010", loc, format!("애니메이션에 `{part}` 이(가) 없음")).hint =
                    format!("{name}.frame 지금 장(0부터), .fresh 이번 틱에 다음 장으로 넘어옴, .looped 처음으로 돌아옴, .ended 이번 틱에 끝남, .done 끝난 채로 있음, .speed 퍼센트");
                lit(0, Kind::Bad, loc)
            }
        }
    }

    /// 바꾸는 것의 이름을 writes 에 적는다
    fn touch(&self, cx: &mut Cx, h: Held) {
        cx.writes.insert(match h {
            Held::State(i) => self.p.states[i].name.clone(),
            Held::Field(slot, _) => self.p.pools[cx.locals[slot].pool.unwrap()].name.clone(),
        });
    }
    fn rewind(h: Held, loc: Loc) -> Vec<St> {
        [FRAME, CLOCK, NEWS].map(|n| h.set(n, num(0, loc), loc)).into()
    }
    fn made(stmts: Vec<St>, loc: Loc) -> St {
        St { k: S::Scope(Scope::Made, vec![], stmts), loc }
    }

    /// `look = 클립`: 다른 클립이면 처음부터, 같은 클립이면 이어서
    pub(super) fn turn(&mut self, cx: &mut Cx, h: Held, v: E, loc: Loc) -> St {
        self.touch(cx, h);
        let kind = v.kind;
        let mut out = vec![];
        let v = self.hold(cx, &mut out, "(clip)".into(), v);
        let mut now = h.get(0, loc);
        now.kind = kind;
        let mut then = vec![h.set(0, v.clone(), loc)];
        then.extend(Self::rewind(h, loc));
        out.push(St { k: S::If(op(Op::Ne, now, v), then, vec![]), loc });
        Self::made(out, loc)
    }

    pub(super) fn effect(&mut self, cx: &mut Cx, of: &Ex, what: &EffectX, loc: Loc) -> Option<St> {
        let name = match what {
            EffectX::Restart => "restart",
            EffectX::Flash(..) => "flash",
            EffectX::Blink(_) => "blink",
        };
        self.act(cx, loc, name);
        let e = self.expr(cx, of);
        let Some(h) = Held::of(&e).filter(|_| self.p.anim(e.kind).is_some()) else {
            if e.kind != Kind::Bad {
                self.err("E016", loc, format!("{name} 은(는) 애니메이션을 가진 것에만 쓴다")).hint =
                    "anim 으로 선언한 이름을 타입으로 가진 state 나 풀의 필드. 다른 그림은 draw 에서 `flash #white when 조건 { image(..) }` 로 감싼다".into();
            }
            return None;
        };
        self.touch(cx, h);
        let long = |ck: &mut Self, cx: &mut Cx, e: &Ex| {
            let e = ck.want(cx, e, Kind::Int, "틱");
            clamp(e, num(0, loc), num(LONG, loc))
        };
        let out = match what {
            EffectX::Restart => Self::rewind(h, loc),
            EffectX::Flash(color, n) => {
                let color = self.want(cx, color, Kind::Int, "색");
                let n = long(self, cx, n);
                vec![h.set(self.spot("flash"), n, loc), h.set(self.spot("tint"), clamp(color, num(0, loc), num(0xffffff, loc)), loc)]
            }
            EffectX::Blink(n) => {
                let n = long(self, cx, n);
                vec![h.set(self.spot("blink"), n, loc)]
            }
        };
        Some(Self::made(out, loc))
    }

    /// `image(look, x, y)`: 지금 장을, 걸린 효과와 함께
    pub(super) fn figure(&mut self, cx: &mut Cx, args: &[Arg], loc: Loc) -> Option<St> {
        let mut es = vec![];
        for (i, a) in args.iter().enumerate() {
            let Arg::E(e) = a else {
                self.err("E015", loc, "image 인자가 맞지 않음").hint = "image(애니메이션, x, y) 또는 끝에 좌우반전bool".into();
                return None;
            };
            let e = self.expr(cx, e);
            match i {
                0 => {}
                3 => self.expect(&e, Kind::Bool, "좌우반전"),
                _ => self.expect(&e, Kind::Int, "image"),
            }
            es.push(e);
        }
        let what = es.remove(0);
        if what.kind == Kind::Bad {
            return None;
        }
        let Some(a) = self.p.anim(what.kind).cloned() else {
            self.err("E016", loc, "image 의 첫 인자는 스프라이트나 애니메이션이어야 함").hint = "sprite 이름, anim 타입의 state 나 필드, 또는 hero.run 같은 클립".into();
            return None;
        };
        if !(2..=3).contains(&es.len()) {
            self.err("E015", loc, "image 인자가 맞지 않음").hint = "image(애니메이션, x, y) 또는 끝에 좌우반전bool".into();
            return None;
        }
        if es.len() == 2 {
            es.push(lit(0, Kind::Bool, loc));
        }
        // 재생이 없는 값(let 에 담은 것, 클립의 이름)은 첫 장
        let h = Held::of(&what);
        let mut at = op(Op::Mul, E { kind: Kind::Int, ..what }, num(a.frames, loc));
        if let Some(h) = h {
            at = op(Op::Add, at, h.get(FRAME, loc));
        }
        es.push(E { k: K::Arr(a.pic, at.into()), kind: Kind::Int, loc });
        let mut out = St { k: S::Draw(Draw::Pick, es, vec![]), loc };
        let u = self.p.uses;
        if let (Some(h), true) = (h, u.flash) {
            let on = op(Op::Gt, h.get(self.spot("flash"), loc), num(0, loc));
            out = St { k: S::Scope(Scope::Flash, vec![h.get(self.spot("tint"), loc), on], vec![out]), loc };
        }
        if let (Some(h), true) = (h, u.blink) {
            let mut seen = op(Op::Lt, op(Op::Mod, h.get(self.spot("blink"), loc), num(8, loc)), num(4, loc));
            if u.flash {
                // 맞는 순간의 반짝임을 깜빡임이 가리지 않게
                seen = op(Op::Or, op(Op::Gt, h.get(self.spot("flash"), loc), num(0, loc)), seen);
            }
            out = Self::made(vec![St { k: S::If(seen, vec![out], vec![]), loc }], loc);
        }
        Some(out)
    }

    /// 재생 하나를 한 틱 돌린다. 한 틱에 많아야 한 장이라, 아무리 빨라도 거치지 않는 장이 없다
    fn advance(&mut self, a: &AnimD, h: Held, when: Option<&E>, loc: Loc) -> Vec<St> {
        let u = self.p.uses;
        let (zero, one) = (num(0, loc), num(1, loc));
        let table = |t: usize, at: E| E { k: K::Arr(t, at.into()), kind: Kind::Int, loc };
        let (clip, frame, clock) = (h.get(0, loc), h.get(FRAME, loc), h.get(CLOCK, loc));
        let over = |e: E| when_done(h, e, loc);
        let step = if u.speed { h.get(self.spot("speed"), loc) } else { one.clone() };
        let mut len = table(a.len, op(Op::Add, op(Op::Mul, clip.clone(), num(a.frames, loc)), frame.clone()));
        if u.speed {
            len = op(Op::Mul, len, num(100, loc));
        }
        let most = if u.speed { (a.most * 100).max(FAST) } else { a.most };
        let t = op(Op::Add, clock, step.clone());
        let news = |e: E| h.set(NEWS, e, loc);
        // 남은 만큼은 다음 장으로 넘긴다
        let rest = h.set(CLOCK, if u.speed { clamp(op(Op::Sub, t.clone(), len.clone()), zero.clone(), step) } else { zero.clone() }, loc);
        let branch = |c: E, a: Vec<St>, b: Vec<St>| St { k: S::If(c, a, b), loc };
        let stay = vec![h.set(CLOCK, clamp(t.clone(), zero.clone(), num(most, loc)), loc), news(over(zero.clone()))];
        // clock 을 바꾸기 전에 셈해야 하므로 rest 가 먼저다
        let next = vec![rest.clone(), h.set(FRAME, clamp(op(Op::Add, frame.clone(), one.clone()), zero.clone(), num(a.frames - 1, loc)), loc), news(one.clone())];
        let back = vec![rest, h.set(FRAME, zero.clone(), loc), news(num(2, loc))];
        let end = vec![news(over(num(3, loc)))];
        let around = branch(op(Op::Eq, table(a.once, clip.clone()), one.clone()), end, back);
        let turn = branch(op(Op::Lt, frame, table(a.last, clip)), next, vec![around]);
        let go = branch(op(Op::Lt, t, len), stay, vec![turn]);
        let mut out = match when {
            Some(c) => vec![branch(c.clone(), vec![go], vec![news(over(zero.clone()))])],
            None => vec![go],
        };
        for part in [(u.flash, "flash"), (u.blink, "blink")].iter().filter(|p| p.0).map(|p| self.spot(p.1)) {
            out.push(h.set(part, clamp(op(Op::Sub, h.get(part, loc), one.clone()), zero.clone(), num(LONG, loc)), loc));
        }
        out
    }

    /// 모든 재생을 돌리는 system 하나
    pub(super) fn play(&mut self, anims: &[(&AnimX, Loc)]) -> Option<SysD> {
        let loc = anims.first()?.1;
        let mut cx = Cx::new(Mode::Draw);
        let mut stmts = vec![];
        let mut whens = vec![];
        for (a, _) in anims {
            let e = a.when.as_ref().map(|e| self.want(&mut cx, e, Kind::Bool, "when"));
            whens.push(e.map(|e| self.hold(&mut cx, &mut stmts, format!("{}.when", a.name), e)));
        }
        let of = |k: Kind, p: &Program| p.anims.iter().position(|a| Kind::Enum(a.of) == k);
        let idle = stmts.len();
        for i in 0..self.p.states.len() {
            if let Some(n) = of(self.p.states[i].ty.kind, &self.p) {
                let a = self.p.anims[n].clone();
                stmts.extend(self.advance(&a, Held::State(i), whens[n].as_ref(), anims[n].1));
            }
        }
        for pool in 0..self.p.pools.len() {
            let held: Vec<(usize, usize)> = self.p.pools[pool].fields.iter().enumerate().filter_map(|(f, d)| Some((f, of(d.1.kind, &self.p)?))).collect();
            if held.is_empty() {
                continue;
            }
            cx.locals.push(Local { name: "(anim)".into(), ty: None, pool: Some(pool) });
            cx.mutable.push(false);
            let slot = cx.locals.len() - 1;
            let mut body = vec![];
            for (f, n) in held {
                let a = self.p.anims[n].clone();
                body.extend(self.advance(&a, Held::Field(slot, f), whens[n].as_ref(), anims[n].1));
            }
            stmts.push(St { k: S::ForPool { slot, pool, keep: vec![], body }, loc });
        }
        // 재생하는 것이 없으면 할 일도 없다
        (stmts.len() > idle).then(|| SysD { name: "(animation)".into(), body: Body { locals: cx.locals, stmts }, loc })
    }
}

/// 이미 끝난 재생이면 끝난 채로(4), 아니면 e
fn when_done(h: Held, e: E, loc: Loc) -> E {
    when(op(Op::Ge, h.get(NEWS, loc), num(3, loc)), num(4, loc), e)
}
