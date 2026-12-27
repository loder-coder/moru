//! 의미 검사: AST → IR. 이름, 타입, 효과(writes), 재귀 금지, 완전한 match를 확인한다.

use crate::diag::{Diag, Loc, Sources};
use crate::ir::*;
use crate::syntax::*;
use std::collections::{BTreeSet, HashMap};

mod visual;
use visual::{fresh, Held};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Sym {
    Const(i64),
    Enum(usize),
    State(usize),
    Pool(usize),
    Array(usize),
    Map(usize),
    Sprite(usize),
    Sound(usize),
    Music(usize),
    Camera(usize),
    Layer(usize),
    Fn(usize),
    Action(usize),
    System,
}

pub const COLORS: &[(&str, char, u32)] = &[
    ("black", 'K', 0x1a1c2c),
    ("ink", 'I', 0x333c57),
    ("slate", 'D', 0x566c86),
    ("gray", 'A', 0x94b0c2),
    ("white", 'W', 0xf4f4f4),
    ("red", 'R', 0xb13e53),
    ("orange", 'O', 0xef7d57),
    ("yellow", 'Y', 0xffcd75),
    ("lime", 'L', 0xa7f070),
    ("green", 'G', 0x38b764),
    ("teal", 'T', 0x257179),
    ("navy", 'N', 0x29366f),
    ("blue", 'B', 0x3b5dc9),
    ("sky", 'S', 0x41a6f6),
    ("cyan", 'C', 0x73eff7),
    ("violet", 'V', 0x5d275d),
    ("pink", 'P', 0xff9bb3),
    ("brown", 'U', 0x8a5a3c),
];

fn color(s: &str) -> Option<u32> {
    if let Some(c) = COLORS.iter().find(|c| c.0 == s) {
        return Some(c.2);
    }
    if s.len() == 6 {
        u32::from_str_radix(s, 16).ok()
    } else {
        None
    }
}

fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut prev = row[0];
        row[0] = i;
        for j in 1..=b.len() {
            let cur = row[j];
            row[j] = (prev + (a[i - 1] != b[j - 1]) as usize).min(row[j] + 1).min(row[j - 1] + 1);
            prev = cur;
        }
    }
    row[b.len()]
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    /// 상태를 바꿀 수 있음 (system, action, start)
    Act,
    Draw,
    /// fn, 규칙, 목표, 기대
    Pure,
}

struct Cx {
    mode: Mode,
    locals: Vec<Local>,
    scope: Vec<(String, usize)>,
    mutable: Vec<bool>,
    rand_ok: bool,
    old_ok: bool,
    /// 지금 돌고 있는 풀
    open: Vec<usize>,
    /// keep 을 읽는 중이면 그 반복의 변수
    keeping: Option<String>,
    /// scenario 의 expect 인가
    scenario: bool,
    /// draw 에서 지금 열려 있는 묶음들
    scopes: Vec<Scope>,
    writes: BTreeSet<String>,
    spawns: BTreeSet<usize>,
    /// 부른 action과 그때 열려 있던 풀
    calls: Vec<(usize, Vec<usize>, Loc)>,
    fn_calls: Vec<usize>,
}

impl Cx {
    fn new(mode: Mode) -> Cx {
        Cx {
            mode,
            locals: vec![],
            scope: vec![],
            mutable: vec![],
            rand_ok: false,
            old_ok: false,
            open: vec![],
            keeping: None,
            scenario: false,
            scopes: vec![],
            writes: BTreeSet::new(),
            spawns: BTreeSet::new(),
            calls: vec![],
            fn_calls: vec![],
        }
    }
}

/// art/ 에서 읽은 그림 하나: 폭, 높이, 점들(투명은 u32::MAX). 읽지 못했으면 까닭.
pub type Picture = Result<(i64, i64, Vec<u32>), String>;
pub type Art = std::collections::BTreeMap<String, Picture>;

struct Ck<'a> {
    art: &'a Art,
    p: Program,
    syms: HashMap<String, Sym>,
    errs: Vec<Diag>,
}

const BAD: Ty = Ty { kind: Kind::Bad, lo: 0, hi: 0 };

fn lit(n: i64, kind: Kind, loc: Loc) -> E {
    E { k: K::Lit(n), kind, loc }
}

/// 악보 한 줄을 읽는다. 음: C4 C#4 Db4, 이음 -, 쉼 ., 마디 구분 | 는 무시한다.
fn score(line: &str, drum: bool) -> Result<Vec<Beat>, String> {
    let mut v = vec![];
    for w in line.split_whitespace().filter(|w| *w != "|") {
        v.push(match w {
            "." => Beat::Rest,
            "-" => Beat::Hold,
            "k" | "s" | "h" if drum => Beat::Hit(w.chars().next().unwrap()),
            _ if drum => return Err(w.into()),
            _ => {
                let mut c = w.chars();
                let step = "C D EF G A B".find(c.next().unwrap()).ok_or(w)? as i64;
                let rest = c.as_str();
                let (shift, octave) = match rest.chars().next() {
                    Some('#') => (1, &rest[1..]),
                    Some('b') => (-1, &rest[1..]),
                    _ => (0, rest),
                };
                let octave: i64 = octave.parse().map_err(|_| w)?;
                let n = (octave + 1) * 12 + step + shift;
                if !(1..=8).contains(&octave) {
                    return Err(w.into());
                }
                Beat::Note(n as u8)
            }
        });
    }
    Ok(v)
}

impl Ck<'_> {
    fn err(&mut self, code: &'static str, loc: Loc, m: impl Into<String>) -> &mut Diag {
        self.errs.push(Diag::new(code, loc, m));
        self.errs.last_mut().unwrap()
    }

    fn unknown(&mut self, name: &str, loc: Loc, cx: Option<&Cx>) {
        let mut names: Vec<&String> = self.syms.keys().collect();
        if let Some(cx) = cx {
            names.extend(cx.scope.iter().map(|s| &s.0));
        }
        let near = names.into_iter().map(|n| (distance(n, name), n)).min().filter(|x| x.0 <= 2).map(|x| x.1.clone());
        let keeping = cx.is_some_and(|c| c.keeping.as_deref() == Some(name));
        let d = self.err("E010", loc, format!("`{name}` 이(가) 선언되지 않음"));
        if keeping {
            d.message = format!("keep 은 도는 변수 `{name}` 을(를) 볼 수 없음");
            d.hint = "keep 은 반복을 시작하기 전에도, 다 끝난 뒤에도 참이어야 하는 조건이라 도는 변수가 없다. 어디까지 했는지가 필요하면 반복 밖의 var 에 적는다".into();
        } else if let Some(n) = near {
            d.hint = format!("혹시 `{n}`?");
        }
    }

    fn keep(&mut self, cx: &mut Cx, v: &str, keep: &[Ex]) -> Vec<E> {
        let outer = cx.keeping.replace(v.to_string());
        let out = keep.iter().map(|k| self.want(cx, k, Kind::Bool, "keep")).collect();
        cx.keeping = outer;
        out
    }

    fn declare(&mut self, name: &str, s: Sym, loc: Loc) {
        if name == "result" || name == "Key" || name == "random" {
            self.err("E011", loc, format!("`{name}` 은(는) 언어가 쓰는 이름"));
        }
        if self.syms.insert(name.to_string(), s).is_some() {
            self.err("E011", loc, format!("`{name}` 이(가) 두 번 선언됨")).hint = "이름은 종류가 달라도 전체에서 하나뿐이어야 한다".into();
        }
    }

    fn konst(&mut self, e: &Ex) -> i64 {
        fn go(c: &Ck, e: &Ex) -> Option<i64> {
            Some(match &e.k {
                X::Int(n) => *n,
                X::Name(n) => match c.syms.get(n) {
                    Some(Sym::Const(v)) => *v,
                    _ => return None,
                },
                X::Neg(a) => -go(c, a)?,
                X::Call(n, args) => match &args[..] {
                    [Ex { k: X::Name(a), .. }] => c.size(n, a)?,
                    _ => return None,
                },
                X::Bin(op, a, b) => {
                    let (a, b) = (go(c, a)?, go(c, b)?);
                    match *op {
                        "+" => a.checked_add(b)?,
                        "-" => a.checked_sub(b)?,
                        "*" => a.checked_mul(b)?,
                        "/" if b > 0 => a.div_euclid(b),
                        "%" if b > 0 => a.rem_euclid(b),
                        _ => return None,
                    }
                }
                _ => return None,
            })
        }
        match go(self, e) {
            Some(n) if n.abs() <= 1 << 40 => n,
            _ => {
                self.err("E012", e.loc, "여기에는 상수식이 필요함").hint = "정수, 앞에서 선언한 const, len(배열), + - * / % 만 쓸 수 있다".into();
                0
            }
        }
    }

    /// len(배열), width(맵 또는 스프라이트), height(..)
    fn size(&self, f: &str, of: &str) -> Option<i64> {
        Some(match (f, self.syms.get(of)?) {
            ("len", Sym::Array(i)) => self.p.arrays[*i].init.len() as i64,
            ("width", Sym::Map(i)) => self.p.maps[*i].w,
            ("height", Sym::Map(i)) => self.p.maps[*i].h,
            ("width", Sym::Sprite(i)) => self.p.sprites[*i].w,
            ("height", Sym::Sprite(i)) => self.p.sprites[*i].h,
            ("width", Sym::Enum(i)) => self.p.anim(Kind::Enum(*i))?.w,
            ("height", Sym::Enum(i)) => self.p.anim(Kind::Enum(*i))?.h,
            // 네모난 칸이면 세계에서의 크기
            ("width", Sym::Layer(i)) if self.p.layers[*i].square() => self.p.layers[*i].w * self.p.layers[*i].right[0],
            ("height", Sym::Layer(i)) if self.p.layers[*i].square() => self.p.layers[*i].h * self.p.layers[*i].down[1],
            _ => return None,
        })
    }

    fn ty(&mut self, t: &TyX) -> Ty {
        match t {
            TyX::Int(a, b) => {
                let (lo, hi) = (self.konst(a), self.konst(b));
                if lo > hi {
                    self.err("E013", a.loc, format!("빈 범위: {lo} to {hi}"));
                    return Ty { kind: Kind::Int, lo, hi: lo };
                }
                Ty { kind: Kind::Int, lo, hi }
            }
            TyX::Name(n, _) if n == "bool" => Ty { kind: Kind::Bool, lo: 0, hi: 1 },
            TyX::Name(n, loc) => match self.syms.get(n) {
                Some(Sym::Enum(i)) => {
                    let i = *i;
                    Ty { kind: Kind::Enum(i), lo: 0, hi: self.p.enums[i].variants.len() as i64 - 1 }
                }
                _ => {
                    self.err("E014", *loc, format!("`{n}` 은(는) 타입이 아님")).hint = "타입: int[a to b], bool, enum 이름".into();
                    BAD
                }
            },
        }
    }

    fn kind_name(&self, k: Kind) -> String {
        match k {
            Kind::Int => "int".into(),
            Kind::Bool => "bool".into(),
            Kind::Enum(i) => self.p.enums[i].name.clone(),
            Kind::Bad => "?".into(),
        }
    }

    fn expect(&mut self, e: &E, k: Kind, what: &str) {
        if e.kind != k && e.kind != Kind::Bad && k != Kind::Bad {
            let m = format!("{what}: {} 이(가) 필요한데 {} 임", self.kind_name(k), self.kind_name(e.kind));
            self.err("E015", e.loc, m);
        }
    }

    fn want(&mut self, cx: &mut Cx, e: &Ex, k: Kind, what: &str) -> E {
        let e = self.expr(cx, e);
        self.expect(&e, k, what);
        e
    }

    fn elem(&mut self, cx: &Cx, name: &str, loc: Loc) -> Option<(usize, usize)> {
        match cx.scope.iter().rev().find(|s| s.0 == name) {
            Some((_, slot)) => match cx.locals[*slot].pool {
                Some(p) => Some((*slot, p)),
                None => {
                    self.err("E016", loc, format!("`{name}` 은(는) 풀의 원소가 아님"));
                    None
                }
            },
            None => {
                self.unknown(name, loc, Some(cx));
                None
            }
        }
    }

    fn pool(&mut self, cx: &Cx, name: &str, loc: Loc) -> Option<usize> {
        match self.syms.get(name) {
            Some(Sym::Pool(i)) => Some(*i),
            Some(_) => {
                self.err("E016", loc, format!("`{name}` 은(는) 풀이 아님"));
                None
            }
            None => {
                self.unknown(name, loc, Some(cx));
                None
            }
        }
    }

    fn bind(&mut self, cx: &mut Cx, name: &str, l: Local, mutable: bool, loc: Loc) -> usize {
        if self.syms.contains_key(name) || cx.scope.iter().any(|s| s.0 == name) {
            self.err("E011", loc, format!("`{name}` 은(는) 이미 쓰는 이름")).hint = "가리기(shadowing)는 금지다. 다른 이름을 쓴다.".into();
        }
        cx.locals.push(l);
        cx.mutable.push(mutable);
        cx.scope.push((name.to_string(), cx.locals.len() - 1));
        cx.locals.len() - 1
    }

    /// 입력을 읽어도 되는 자리인가. 입력은 틱마다 바뀌므로 규칙이 읽으면 뜻이 없다.
    fn live(&mut self, cx: &Cx, loc: Loc) {
        if cx.mode == Mode::Pure {
            self.err("E019", loc, "입력은 fn 과 명세에서 읽을 수 없음").hint = "fn 에는 인자로 넘기고, 규칙에는 입력을 옮겨 적은 state 를 쓴다".into();
        }
    }

    fn key(&mut self, e: &Ex) -> u8 {
        if let X::Field(a, b) = &e.k {
            if a == "Key" {
                if let Some(i) = KEYS.iter().position(|k| k == b) {
                    return i as u8;
                }
            }
        }
        self.err("E017", e.loc, "키 이름이 필요함").hint = format!("Key.{}", KEYS.join(", Key."));
        0
    }

    fn expr(&mut self, cx: &mut Cx, e: &Ex) -> E {
        let loc = e.loc;
        let bad = lit(0, Kind::Bad, loc);
        let (k, kind) = match &e.k {
            X::Int(n) => (K::Lit(*n), Kind::Int),
            X::Bool(b) => (K::Lit(*b as i64), Kind::Bool),
            X::Color(c) => match color(c) {
                Some(c) => (K::Lit(c as i64), Kind::Int),
                None => {
                    self.err("E018", loc, format!("모르는 색 #{c}")).hint = format!("#RRGGBB 또는 {}", COLORS.iter().map(|c| format!("#{}", c.0)).collect::<Vec<_>>().join(" "));
                    return bad;
                }
            },
            X::Name(n) => {
                if let Some((_, slot)) = cx.scope.iter().rev().find(|s| s.0 == *n) {
                    let l = &cx.locals[*slot];
                    if l.pool.is_some() {
                        self.err("E016", loc, format!("`{n}` 은(는) 원소라서 값으로 쓸 수 없음")).hint = format!("{n}.필드, {n}.alive, {n}.id 로 쓴다");
                        return bad;
                    }
                    return E { k: K::Local(*slot), kind: l.ty.map_or(Kind::Int, |t| t.kind), loc };
                }
                match self.syms.get(n) {
                    Some(Sym::Const(v)) => (K::Lit(*v), Kind::Int),
                    Some(Sym::State(i)) => (K::State(*i), self.p.states[*i].ty.kind),
                    Some(Sym::Pool(_)) => {
                        self.err("E016", loc, format!("풀 `{n}` 은(는) 값이 아님")).hint = format!("count({n}), any(x in {n}: ...), for x in {n} 로 쓴다");
                        return bad;
                    }
                    Some(_) => {
                        self.err("E016", loc, format!("`{n}` 은(는) 값이 아님"));
                        return bad;
                    }
                    None if n == "mouse_x" || n == "mouse_y" => {
                        self.live(cx, loc);
                        (if n == "mouse_x" { K::MouseX } else { K::MouseY }, Kind::Int)
                    }
                    None => {
                        self.unknown(n, loc, Some(cx));
                        return bad;
                    }
                }
            }
            X::Field(a, b) if matches!(self.syms.get(a), Some(Sym::Camera(_))) => return self.camera_at(cx, a, b, loc),
            X::Field(a, b) if matches!(self.syms.get(a), Some(Sym::State(i)) if self.p.anim(self.p.states[*i].ty.kind).is_some()) => {
                let Some(Sym::State(i)) = self.syms.get(a).copied() else { unreachable!() };
                return self.playing(Held::State(i), self.p.states[i].ty.kind, a, b, loc);
            }
            X::Sub(a, f, b) => {
                let Some((slot, pool)) = self.elem(cx, a, loc) else { return bad };
                let Some(i) = self.p.pools[pool].fields.iter().position(|x| x.0 == *f) else {
                    self.err("E010", loc, format!("{a} 에 필드 `{f}` 이(가) 없음"));
                    return bad;
                };
                return self.playing(Held::Field(slot, i), self.p.pools[pool].fields[i].1.kind, &format!("{a}.{f}"), b, loc);
            }
            X::Field(a, b) => {
                if let Some(Sym::Enum(i)) = self.syms.get(a) {
                    let i = *i;
                    match self.p.enums[i].variants.iter().position(|v| v == b) {
                        Some(j) => (K::Lit(j as i64), Kind::Enum(i)),
                        None => {
                            let all = self.p.enums[i].variants.join(", ");
                            self.err("E010", loc, format!("{a} 에 `{b}` 이(가) 없음")).hint = format!("{a}: {all}");
                            return bad;
                        }
                    }
                } else {
                    let Some((slot, pool)) = self.elem(cx, a, loc) else { return bad };
                    if b == "alive" {
                        (K::Alive(slot), Kind::Bool)
                    } else if b == "id" {
                        (K::Id(slot), Kind::Int)
                    } else {
                        match self.p.pools[pool].fields.iter().position(|f| f.0 == *b) {
                            Some(i) => (K::Field(slot, i), self.p.pools[pool].fields[i].1.kind),
                            None => {
                                let all: Vec<_> = self.p.pools[pool].fields.iter().map(|f| f.0.clone()).filter(|n| !made(n)).collect();
                                self.err("E010", loc, format!("{a} 에 필드 `{b}` 이(가) 없음")).hint = format!("필드: {}, alive, id", all.join(", "));
                                return bad;
                            }
                        }
                    }
                }
            }
            X::Index(n, ix) => match (self.syms.get(n).copied(), ix.len()) {
                (Some(Sym::Array(i)), 1) => {
                    let e = self.want(cx, &ix[0], Kind::Int, "첨자");
                    (K::Arr(i, e.into()), self.p.arrays[i].ty.kind)
                }
                (Some(Sym::Map(i)), 2) => {
                    let x = self.want(cx, &ix[0], Kind::Int, "첨자");
                    let y = self.want(cx, &ix[1], Kind::Int, "첨자");
                    (K::Map(i, x.into(), y.into()), Kind::Int)
                }
                (None, _) => {
                    self.unknown(n, loc, Some(cx));
                    return bad;
                }
                _ => {
                    self.err("E016", loc, format!("`{n}` 을(를) 이렇게 첨자로 읽을 수 없음")).hint = "array/data 는 a[i], map 은 m[x, y]".into();
                    return bad;
                }
            },
            X::Call(n, args) => return self.call(cx, n, args, loc),
            X::Bin(op, a, b) => {
                let bools = matches!(*op, "and" | "or" | "implies");
                let a = self.expr(cx, a);
                let b = self.expr(cx, b);
                let o = match *op {
                    "+" => Op::Add,
                    "-" => Op::Sub,
                    "*" => Op::Mul,
                    "/" => Op::Div,
                    "%" => Op::Mod,
                    "==" => Op::Eq,
                    "!=" => Op::Ne,
                    "<" => Op::Lt,
                    "<=" => Op::Le,
                    ">" => Op::Gt,
                    ">=" => Op::Ge,
                    "and" => Op::And,
                    "or" => Op::Or,
                    _ => Op::Implies,
                };
                if matches!(o, Op::Eq | Op::Ne) {
                    let k = a.kind;
                    self.expect(&b, k, "비교의 양쪽 타입");
                } else {
                    let k = if bools { Kind::Bool } else { Kind::Int };
                    self.expect(&a, k, op);
                    self.expect(&b, k, op);
                }
                let kind = if matches!(o, Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Mod) { Kind::Int } else { Kind::Bool };
                (K::Bin(o, a.into(), b.into()), kind)
            }
            X::Not(a) => (K::Not(self.want(cx, a, Kind::Bool, "not").into()), Kind::Bool),
            X::Neg(a) => (K::Neg(self.want(cx, a, Kind::Int, "-").into()), Kind::Int),
            X::If(c, a, b) => {
                let c = self.want(cx, c, Kind::Bool, "if 조건");
                let a = self.expr(cx, a);
                let b = self.expr(cx, b);
                let kind = a.kind;
                self.expect(&b, kind, "then과 else의 타입");
                (K::If(c.into(), a.into(), b.into()), kind)
            }
            X::Rand(a, b) => {
                if !cx.rand_ok {
                    self.err("E019", loc, "rand 를 여기서 쓸 수 없음").hint = "먼저 `let r = rand(1 to 6)` 으로 뽑고 r 을 쓴다 (system/action/start 안에서만)".into();
                }
                let a = self.want(cx, a, Kind::Int, "rand");
                let b = self.want(cx, b, Kind::Int, "rand");
                cx.writes.insert("random".into());
                (K::Rand(a.into(), b.into()), Kind::Int)
            }
            X::Agg(how, v, over, body, text) => {
                let (over, l) = match &**over {
                    Around::Pool(p) => {
                        if let (None, Some(Sym::Array(i))) = (cx.scope.iter().find(|s| s.0 == *p), self.syms.get(p)) {
                            let n = self.p.arrays[*i].init.len();
                            self.err("E016", loc, format!("`{p}` 은(는) 풀이 아니라 배열")).hint = format!("첨자로 돈다: ({v} in 0 to {}: {p}[{v}] ...)", n - 1);
                            return bad;
                        }
                        let Some(pool) = self.pool(cx, p, loc) else { return bad };
                        (Over::Pool(pool), Local { name: v.clone(), ty: None, pool: Some(pool) })
                    }
                    Around::Range(a, b) => {
                        let (lo, hi) = (self.konst(a), self.konst(b));
                        if lo > hi || hi - lo >= 65536 {
                            self.err("E013", a.loc, format!("범위 {lo} to {hi}: 1~65536칸이어야 함"));
                            return bad;
                        }
                        (Over::Range(lo, hi), Local { name: v.clone(), ty: Some(Ty { kind: Kind::Int, lo, hi }), pool: None })
                    }
                };
                let slot = self.bind(cx, v, l, false, loc);
                let rand = std::mem::replace(&mut cx.rand_ok, false);
                let kind = if *how == How::Sum { Kind::Int } else { Kind::Bool };
                let body = self.want(cx, body, kind, if *how == How::Sum { "sum 의 값" } else { "모으는 조건" });
                cx.rand_ok = rand;
                cx.scope.pop();
                let kind = if matches!(how, How::Any | How::All) { Kind::Bool } else { Kind::Int };
                (K::Agg(Box::new(Agg { how: *how, over, slot, body, text: text.clone() })), kind)
            }
            X::Old(a) => {
                if !cx.old_ok {
                    self.err("E019", loc, "old(...) 는 `rule ...: step` 안에서만 쓴다");
                }
                cx.old_ok = false;
                let a = self.expr(cx, a);
                cx.old_ok = true;
                let kind = a.kind;
                (K::Old(a.into()), kind)
            }
        };
        E { k, kind, loc }
    }

    fn call(&mut self, cx: &mut Cx, n: &str, args: &[Ex], loc: Loc) -> E {
        let bad = lit(0, Kind::Bad, loc);
        let mk = |k, kind| E { k, kind, loc };
        let arity = |c: &mut Ck<'_>, want: usize, sig: &str| {
            if args.len() != want {
                c.err("E015", loc, format!("{n} 인자 {}개 (필요: {want}개)", args.len())).hint = sig.to_string();
            }
            args.len() == want
        };
        match n {
            "playing" => {
                if !arity(self, 1, "playing(음악)") {
                    return bad;
                }
                if !cx.scenario {
                    self.err("E019", loc, "playing(..) 은 scenario 의 expect 에서만 쓸 수 있음").hint = "음악은 게임을 바꾸지 못하는 장식이다. 무엇을 틀지 정하는 state 를 규칙에 쓴다".into();
                    return bad;
                }
                let song = if let X::Name(m) = &args[0].k { self.syms.get(m.as_str()) } else { None };
                match song {
                    Some(Sym::Music(i)) => mk(K::Playing(*i), Kind::Bool),
                    _ => {
                        self.err("E016", args[0].loc, "playing 에는 music 의 이름을 적는다");
                        bad
                    }
                }
            }
            "held" | "pressed" => {
                if !arity(self, 1, "held(Key.Left)") {
                    return bad;
                }
                self.live(cx, loc);
                let k = self.key(&args[0]);
                mk(if n == "held" { K::Held(k) } else { K::Pressed(k) }, Kind::Bool)
            }
            "count" => {
                if !arity(self, 1, "count(풀)") {
                    return bad;
                }
                let X::Name(p) = &args[0].k else {
                    self.err("E016", loc, "count(풀이름)");
                    return bad;
                };
                match self.pool(cx, p, loc) {
                    Some(p) => mk(K::Count(p), Kind::Int),
                    None => bad,
                }
            }
            "len" | "width" | "height" => {
                if let [Ex { k: X::Name(a), .. }] = args {
                    if let Some(v) = self.size(n, a) {
                        return lit(v, Kind::Int, loc);
                    }
                }
                self.err("E015", loc, format!("{n} 의 인자가 잘못됨")).hint = "len(array), width(map, sprite 또는 네모 칸의 tiles), height(..)".into();
                bad
            }
            "abs" | "min" | "max" | "clamp" | "overlap" => {
                let (want, sig) = match n {
                    "abs" => (1, "abs(x)"),
                    "clamp" => (3, "clamp(x, lo, hi)"),
                    "overlap" => (8, "overlap(ax, ay, aw, ah, bx, by, bw, bh) — 두 사각형이 겹치는가"),
                    _ => (2, "min(a, b)"),
                };
                if !arity(self, want, sig) {
                    return bad;
                }
                let keep = cx.rand_ok;
                cx.rand_ok &= n != "overlap"; // 인자를 두 번 쓰므로
                let mut v: Vec<E> = args.iter().map(|a| self.want(cx, a, Kind::Int, n)).collect();
                cx.rand_ok = keep;
                let int = |k| mk(k, Kind::Int);
                match n {
                    "abs" => int(K::Abs(v.remove(0).into())),
                    "min" => int(K::Min(v.remove(0).into(), v.remove(0).into())),
                    "max" => int(K::Max(v.remove(0).into(), v.remove(0).into())),
                    "clamp" => {
                        let inner = int(K::Max(v.remove(0).into(), v.remove(0).into()));
                        int(K::Min(inner.into(), v.remove(0).into()))
                    }
                    _ => {
                        let sum = |a: &E, b: &E| int(K::Bin(Op::Add, a.clone().into(), b.clone().into()));
                        let lt = |a: &E, b: E| mk(K::Bin(Op::Lt, a.clone().into(), b.into()), Kind::Bool);
                        let and = |a: E, b: E| mk(K::Bin(Op::And, a.into(), b.into()), Kind::Bool);
                        and(and(lt(&v[0], sum(&v[4], &v[6])), lt(&v[4], sum(&v[0], &v[2]))), and(lt(&v[1], sum(&v[5], &v[7])), lt(&v[5], sum(&v[1], &v[3]))))
                    }
                }
            }
            _ => match self.syms.get(n).copied() {
                Some(Sym::Fn(i)) => {
                    let ps = self.p.fns[i].params.clone();
                    let sig = ps.iter().map(|p| p.0.clone()).collect::<Vec<_>>().join(", ");
                    if !arity(self, ps.len(), &format!("{n}({sig})")) {
                        return bad;
                    }
                    let v = args.iter().zip(&ps).map(|(a, p)| self.want(cx, a, p.1.kind, &p.0)).collect();
                    cx.fn_calls.push(i);
                    mk(K::Call(i, v), self.p.fns[i].ret.kind)
                }
                Some(Sym::Action(_)) => {
                    self.err("E019", loc, format!("action `{n}` 은(는) 식이 아니라 문장임")).hint = format!("do {n}(...)");
                    bad
                }
                None if n == "solid" => self.solid(cx, args, loc),
                _ => {
                    self.unknown(n, loc, Some(cx));
                    bad
                }
            },
        }
    }

    fn block(&mut self, cx: &mut Cx, b: &[Stm]) -> Vec<St> {
        let n = cx.scope.len();
        let v = b.iter().filter_map(|s| self.stmt(cx, s)).collect();
        cx.scope.truncate(n);
        v
    }

    fn act(&mut self, cx: &Cx, loc: Loc, what: &str) {
        if cx.mode != Mode::Act {
            self.err("E019", loc, format!("{what}: draw 안에서는 상태를 바꿀 수 없음")).hint = "draw 는 상태를 읽어서 그리기만 한다. 바꾸는 일은 system 에서 한다.".into();
        }
    }

    /// rand가 허용되는 자리의 식
    fn value(&mut self, cx: &mut Cx, e: &Ex) -> E {
        cx.rand_ok = cx.mode == Mode::Act;
        let e = self.expr(cx, e);
        cx.rand_ok = false;
        e
    }

    fn stmt(&mut self, cx: &mut Cx, s: &Stm) -> Option<St> {
        let loc = s.loc;
        let k = match &s.k {
            SX::Let(n, e) => {
                let e = self.value(cx, e);
                // let의 범위는 검증기가 식에서 얻는다. 여기서는 종류만 적는다.
                let ty = Ty { kind: e.kind, lo: 0, hi: 0 };
                let slot = self.bind(cx, n, Local { name: n.clone(), ty: Some(ty), pool: None }, false, loc);
                S::Let(slot, None, e)
            }
            SX::Var(n, t, e) => {
                let ty = self.ty(t);
                let e = self.value(cx, e);
                self.expect(&e, ty.kind, n);
                let slot = self.bind(cx, n, Local { name: n.clone(), ty: Some(ty), pool: None }, true, loc);
                S::Let(slot, Some(ty), e)
            }
            SX::Effect(of, what) => return self.effect(cx, of, what, loc),
            SX::Set(target, op, e) => {
                let old = self.expr(cx, target);
                let v = self.value(cx, e);
                let part = match old.k {
                    K::State(i) => self.p.states[i].name.clone(),
                    K::Field(slot, f) => self.p.pools[cx.locals[slot].pool.unwrap()].fields[f].0.clone(),
                    _ => String::new(),
                };
                let inner = matches!(&target.k, X::Field(..) | X::Sub(..)) && !matches!(old.k, K::Field(..) | K::Lit(_)) || made(&part);
                if inner && old.kind != Kind::Bad && !part.ends_with(".speed") {
                    self.err("E019", loc, "엔진이 정하는 값이라 바꿀 수 없음").hint =
                        "카메라는 follow, at, snap 에 적은 식으로만 움직인다. 애니메이션은 `look = hero.run`, `restart look`, `look.speed = 50` 으로 바꾼다".into();
                    return None;
                }
                let kind = old.kind;
                self.expect(&v, kind, "대입");
                let v = if *op == "=" {
                    v
                } else {
                    self.expect(&old, Kind::Int, op);
                    let o = if *op == "+=" { Op::Add } else { Op::Sub };
                    E { k: K::Bin(o, old.clone().into(), v.into()), kind: Kind::Int, loc: e.loc }
                };
                if let (Some(h), true) = (Held::of(&old), self.p.anim(old.kind).is_some()) {
                    self.act(cx, loc, "대입");
                    return Some(self.turn(cx, h, v, loc));
                }
                match old.k {
                    K::State(i) => {
                        self.act(cx, loc, "대입");
                        cx.writes.insert(part.split('.').next().unwrap().into());
                        S::SetState(i, v)
                    }
                    K::Local(i) => {
                        if !cx.mutable[i] {
                            let n = cx.locals[i].name.clone();
                            self.err("E019", loc, format!("`{n}` 은(는) let 이라 바꿀 수 없음")).hint = format!("var {n}: 타입 = 값 으로 선언한다");
                        }
                        S::SetLocal(i, v)
                    }
                    K::Field(slot, f) => {
                        self.act(cx, loc, "대입");
                        cx.writes.insert(self.p.pools[cx.locals[slot].pool.unwrap()].name.clone());
                        S::SetField(slot, f, v)
                    }
                    K::Arr(a, i) => {
                        self.act(cx, loc, "대입");
                        if self.p.arrays[a].konst {
                            self.err("E019", loc, "data 는 바꿀 수 없음").hint = "바꾸려면 array 로 선언한다".into();
                        }
                        cx.writes.insert(self.p.arrays[a].name.clone());
                        S::SetArr(a, *i, v)
                    }
                    K::Lit(_) if old.kind == Kind::Bad => return None,
                    _ => {
                        self.err("E019", loc, "여기에는 대입할 수 없음");
                        return None;
                    }
                }
            }
            SX::Fill(n, e) => {
                self.act(cx, loc, "fill");
                let v = self.expr(cx, e);
                match self.syms.get(n) {
                    Some(Sym::Array(i)) if !self.p.arrays[*i].konst => {
                        let i = *i;
                        let kind = self.p.arrays[i].ty.kind;
                        self.expect(&v, kind, "fill");
                        cx.writes.insert(n.clone());
                        S::Fill(i, v)
                    }
                    _ => {
                        self.err("E016", loc, format!("`{n}` 은(는) array 가 아님"));
                        return None;
                    }
                }
            }
            SX::If(c, a, b) => {
                let c = self.want(cx, c, Kind::Bool, "if 조건");
                S::If(c, self.block(cx, a), self.block(cx, b))
            }
            SX::Match(e, arms) => {
                let e = self.expr(cx, e);
                let mut seen: BTreeSet<i64> = BTreeSet::new();
                let mut out = vec![];
                for (pats, body) in arms {
                    let mut vs = vec![];
                    for p in pats {
                        let q = self.expr(cx, p);
                        self.expect(&q, e.kind, "match 갈래");
                        let K::Lit(n) = q.k else {
                            self.err("E015", p.loc, "match 갈래는 상수여야 함");
                            continue;
                        };
                        if !seen.insert(n) && q.kind != Kind::Bad {
                            self.err("E015", p.loc, "같은 갈래가 두 번 나옴");
                        }
                        vs.push(n);
                    }
                    out.push((vs, self.block(cx, body)));
                }
                match e.kind {
                    Kind::Enum(i) => {
                        let miss: Vec<String> =
                            (0..self.p.enums[i].variants.len()).filter(|j| !seen.contains(&(*j as i64))).map(|j| format!("{}.{}", self.p.enums[i].name, self.p.enums[i].variants[j])).collect();
                        if !miss.is_empty() {
                            self.err("E021", loc, format!("match 에 빠진 갈래: {}", miss.join(", "))).hint = "할 일이 없는 갈래도 `X.Y => { }` 로 적는다".into();
                        }
                    }
                    Kind::Bad => {}
                    _ => {
                        self.err("E015", loc, "match 는 enum 에만 쓴다").hint = "수와 bool 은 if 를 쓴다".into();
                    }
                }
                S::Match(e, out)
            }
            SX::ForPool(v, p, keep, body) => {
                let pool = self.pool(cx, p, loc)?;
                let keep = self.keep(cx, v, keep);
                let n = cx.scope.len();
                let slot = self.bind(cx, v, Local { name: v.clone(), ty: None, pool: Some(pool) }, false, loc);
                cx.open.push(pool);
                let body = self.block(cx, body);
                cx.open.pop();
                cx.scope.truncate(n);
                S::ForPool { slot, pool, keep, body }
            }
            SX::ForRange(v, a, b, keep, body) => {
                let lo = self.want(cx, a, Kind::Int, "for 시작");
                let hi = self.want(cx, b, Kind::Int, "for 끝");
                let keep = self.keep(cx, v, keep);
                let n = cx.scope.len();
                let ty = Ty { kind: Kind::Int, lo: 0, hi: 0 };
                let slot = self.bind(cx, v, Local { name: v.clone(), ty: Some(ty), pool: None }, false, loc);
                let body = self.block(cx, body);
                cx.scope.truncate(n);
                S::ForRange { slot, lo, hi, keep, body }
            }
            SX::Spawn(p, fs, els) => {
                self.act(cx, loc, "spawn");
                let pool = self.pool(cx, p, loc)?;
                if cx.open.contains(&pool) {
                    self.err("E022", loc, format!("{p} 을(를) 도는 중에 {p} 에 spawn 할 수 없음")).hint = "반복이 새 원소를 만날지 불분명해진다. 필요한 값을 var 에 모아 반복 뒤에 spawn 한다.".into();
                }
                cx.writes.insert(p.clone());
                cx.spawns.insert(pool);
                let decl = self.p.pools[pool].fields.clone();
                for (f, e) in fs {
                    if !decl.iter().any(|d| d.0 == *f) {
                        self.err("E010", e.loc, format!("{p} 에 필드 `{f}` 이(가) 없음"));
                    }
                }
                let mut vals = vec![];
                for (name, ty) in &decl {
                    if made(name) {
                        vals.push(lit(fresh(name), ty.kind, loc)); // 재생은 처음부터
                        continue;
                    }
                    let mut hits = fs.iter().filter(|f| f.0 == *name);
                    match (hits.next(), hits.next()) {
                        (Some(f), None) => {
                            let v = self.value(cx, &f.1);
                            self.expect(&v, ty.kind, name);
                            vals.push(v);
                        }
                        (None, _) => {
                            self.err("E023", loc, format!("spawn {p}: 필드 `{name}` 이(가) 빠짐"));
                        }
                        _ => {
                            self.err("E023", loc, format!("spawn {p}: 필드 `{name}` 이(가) 두 번 나옴"));
                        }
                    }
                }
                let els = self.block(cx, els);
                S::Spawn(pool, vals, els)
            }
            SX::Kill(n) => {
                self.act(cx, loc, "kill");
                let (slot, pool) = self.elem(cx, n, loc)?;
                cx.writes.insert(self.p.pools[pool].name.clone());
                S::Kill(slot)
            }
            SX::Clear(n) => {
                self.act(cx, loc, "clear");
                let pool = self.pool(cx, n, loc)?;
                if cx.open.contains(&pool) {
                    self.err("E022", loc, format!("{n} 을(를) 도는 중에 clear 할 수 없음")).hint = "kill 을 쓴다".into();
                }
                cx.writes.insert(n.clone());
                cx.spawns.insert(pool);
                S::Clear(pool)
            }
            SX::Assert(e) => S::Assert(self.want(cx, e, Kind::Bool, "assert")),
            SX::Assume(e, why) => S::Assume(self.want(cx, e, Kind::Bool, "assume"), why.clone()),
            SX::Do(n, args) => {
                self.act(cx, loc, "do");
                let Some(Sym::Action(i)) = self.syms.get(n).copied() else {
                    if self.syms.contains_key(n) {
                        self.err("E016", loc, format!("`{n}` 은(는) action 이 아님"));
                    } else {
                        self.unknown(n, loc, Some(cx));
                    }
                    return None;
                };
                let ps = self.p.actions[i].params.clone();
                if ps.len() != args.len() {
                    self.err("E015", loc, format!("{n} 인자 {}개 (필요: {}개)", args.len(), ps.len()));
                }
                let mut v = vec![];
                for (a, p) in args.iter().zip(&ps) {
                    let e = self.value(cx, a);
                    self.expect(&e, p.1.kind, &p.0);
                    v.push(e);
                }
                cx.calls.push((i, cx.open.clone(), loc));
                S::Do(i, v)
            }
            SX::Play(n) => {
                self.act(cx, loc, "play");
                match self.syms.get(n) {
                    Some(Sym::Sound(i)) => S::Play(*i),
                    Some(Sym::Music(i)) => S::Music(Some(*i)),
                    Some(_) => {
                        self.err("E016", loc, format!("`{n}` 은(는) sound 나 music 이 아님"));
                        return None;
                    }
                    None => {
                        self.unknown(n, loc, Some(cx));
                        return None;
                    }
                }
            }
            SX::Hush => {
                self.act(cx, loc, "stop music");
                S::Music(None)
            }
            SX::Draw(cmd, args) => return self.draw(cx, cmd, args, loc),
            SX::In(n, by, body) => return self.view(cx, n, by, body, loc),
            SX::Scope(s, vals, body) => return self.scope(cx, *s, vals, body, loc),
        };
        Some(St { k, loc })
    }

    fn draw(&mut self, cx: &mut Cx, cmd: &str, args: &[Arg], loc: Loc) -> Option<St> {
        if cx.mode != Mode::Draw {
            self.err("E019", loc, format!("`{cmd}` 은(는) draw 안에서만 쓴다"));
        }
        if cmd == "background" && cx.scopes.contains(&Scope::Sorted) {
            self.err("E019", loc, "background 는 sorted 안에서 쓸 수 없음").hint = "배경은 줄을 서지 않는다. sorted 앞에 그린다".into();
        }
        let sig = match cmd {
            "background" => "background(색)",
            "rect" => "rect(x, y, w, h, 색)",
            "frame" => "frame(x, y, w, h, 색)",
            "circle" => "circle(x, y, 반지름, 색)",
            "line" => "line(x1, y1, x2, y2, 색)",
            "tiles" => "tiles(타일층) 또는 tiles(타일층, x, y)",
            "image" => "image(스프라이트나 애니메이션, x, y) 또는 끝에 좌우반전bool",
            "text" => "text(x, y, 색, \"글자 {식}\") 또는 끝에 크기(1 to 8)",
            _ => "centered(y, 색, \"글자 {식}\") 또는 끝에 크기(1 to 8)",
        };
        if let (true, Some(Arg::E(e))) = (cmd == "image", args.first()) {
            if !matches!(&e.k, X::Name(n) if matches!(self.syms.get(n), Some(Sym::Sprite(_)))) && !matches!(e.k, X::Int(_)) {
                return self.figure(cx, args, loc);
            }
        }
        let bad = |c: &mut Ck<'_>| {
            c.err("E015", loc, format!("{cmd} 인자가 맞지 않음")).hint = sig.into();
            None
        };
        let mut es = vec![];
        let mut parts = vec![];
        let mut kinds = String::new();
        let (mut sprite, mut layer) = (None, None);
        for (i, a) in args.iter().enumerate() {
            match a {
                Arg::S(s, l) => {
                    kinds.push('s');
                    parts = self.template(cx, s, *l);
                }
                Arg::E(Ex { k: X::Name(n), .. }) if cmd == "image" && i == 0 => match self.syms.get(n) {
                    Some(Sym::Sprite(j)) => sprite = Some(*j),
                    _ => {
                        self.unknown(n, loc, Some(cx));
                        return None;
                    }
                },
                Arg::E(Ex { k: X::Name(n), .. }) if cmd == "tiles" && i == 0 => match self.syms.get(n) {
                    Some(Sym::Layer(j)) => layer = Some(*j),
                    Some(_) => {
                        self.err("E016", loc, format!("`{n}` 은(는) tiles 가 아님")).hint = "tiles 이름 = 맵 size 16 { '#' = 그림 } 으로 먼저 선언한다".into();
                        return None;
                    }
                    None => {
                        self.unknown(n, loc, Some(cx));
                        return None;
                    }
                },
                Arg::E(e) => {
                    let e = self.expr(cx, e);
                    kinds.push(if e.kind == Kind::Bool { 'b' } else { 'i' });
                    if e.kind != Kind::Bool {
                        self.expect(&e, Kind::Int, cmd);
                    }
                    es.push(e);
                }
            }
        }
        let d = match (cmd, kinds.as_str()) {
            ("background", "i") => Draw::Background,
            ("rect", "iiiii") => Draw::Rect,
            ("frame", "iiiii") => Draw::Frame,
            ("circle", "iiii") => Draw::Circle,
            ("line", "iiiii") => Draw::Line,
            ("tiles", "" | "ii") if layer.is_some() => {
                es.resize(2, lit(0, Kind::Int, loc));
                Draw::Tiles(layer.unwrap())
            }
            ("image", "ii" | "iib") if sprite.is_some() => {
                if es.len() == 2 {
                    es.push(lit(0, Kind::Bool, loc));
                }
                Draw::Image(sprite.unwrap())
            }
            ("text", "iiis" | "iiisi") | ("centered", "iis" | "iisi") => {
                if kinds.ends_with('s') {
                    es.push(lit(1, Kind::Int, loc));
                }
                if cmd == "text" {
                    Draw::Text
                } else {
                    Draw::Centered
                }
            }
            _ => return bad(self),
        };
        Some(St { k: S::Draw(d, es, parts), loc })
    }

    fn template(&mut self, cx: &mut Cx, s: &str, loc: Loc) -> Vec<Part> {
        let mut out = vec![];
        let mut rest = s;
        while let Some(i) = rest.find('{') {
            if i > 0 {
                out.push(Part::Lit(rest[..i].into()));
            }
            let Some(j) = rest[i..].find('}') else {
                self.err("E001", loc, "문자열의 { 가 닫히지 않음");
                return out;
            };
            let toks = lex(loc.file, &rest[i + 1..i + j]).map(|t| t.into_iter().map(|x| (x.0, loc)).collect());
            match toks.and_then(|t| Parser::new(t).whole_expr()) {
                Ok(e) => out.push(Part::Num(self.want(cx, &e, Kind::Int, "문자열 속 식"))),
                Err(d) => self.errs.push(d),
            }
            rest = &rest[i + j + 1..];
        }
        if !rest.is_empty() {
            out.push(Part::Lit(rest.into()));
        }
        out
    }
}

/// 원본들을 읽어 IR로 만든다. (파일 이름, 내용, 명세인가), 그림들
pub fn load(files: &[(String, String, bool)], art: &Art) -> (Sources, Result<Program, Vec<Diag>>) {
    let src = Sources { names: files.iter().map(|f| f.0.clone()).collect(), texts: files.iter().map(|f| f.1.clone()).collect() };
    let mut items = vec![];
    let mut errs = vec![];
    let mut uses = Uses::default();
    for (i, (_, text, spec)) in files.iter().enumerate() {
        let read = lex(i as u16, text).and_then(|t| {
            let mut p = Parser::new(t);
            let v = p.file(*spec)?;
            Ok((v, if *spec { Uses::default() } else { p.uses }))
        });
        match read {
            Ok((v, u)) => {
                items.extend(v);
                uses = Uses { speed: uses.speed | u.speed, flash: uses.flash | u.flash, blink: uses.blink | u.blink };
            }
            Err(d) => errs.push(d),
        }
    }
    if errs.is_empty() {
        let mut ck = Ck { art, p: Program { uses, ..Program::default() }, syms: HashMap::new(), errs: vec![] };
        ck.program(items);
        errs = ck.errs;
        if errs.is_empty() {
            return (src, Ok(ck.p));
        }
    }
    errs.sort_by_key(|d| d.loc);
    errs.iter_mut().for_each(|d| src.fill(d));
    (src, Err(errs))
}

/// 증명기가 따라갈 수 없는 집계 (fn 안까지)
fn untracked(p: &Program, e: &E) -> Option<(Loc, &'static str)> {
    let mut hit = None;
    e.walk(&mut |x| match &x.k {
        K::Agg(a) => hit = hit.or(p.trackable(a).err().map(|why| (x.loc, why))),
        K::Call(f, _) => hit = hit.or(untracked(p, &p.fns[*f].body).map(|h| (x.loc, h.1))),
        _ => {}
    });
    hit
}

/// 집계 밖에서 바뀌는 배열을 읽는 곳 (fn 안까지)
fn cell(p: &Program, e: &E) -> Option<Loc> {
    let mut hit = None;
    fn go(p: &Program, e: &E, hit: &mut Option<Loc>) {
        match &e.k {
            K::Agg(_) => return,
            K::Arr(a, _) if !p.arrays[*a].konst => *hit = Some(e.loc),
            K::Call(f, _) if cell(p, &p.fns[*f].body).is_some() => *hit = Some(e.loc),
            _ => {}
        }
        e.each(&mut |x| go(p, x, hit));
    }
    go(p, e, &mut hit);
    hit
}

/// 순환을 찾는다. 있으면 순환에 든 번호 하나.
fn cycle(edges: &[Vec<usize>]) -> Option<usize> {
    fn go(i: usize, edges: &[Vec<usize>], mark: &mut [u8]) -> Option<usize> {
        if mark[i] == 1 {
            return Some(i);
        }
        if mark[i] == 2 {
            return None;
        }
        mark[i] = 1;
        for j in &edges[i] {
            if let Some(c) = go(*j, edges, mark) {
                return Some(c);
            }
        }
        mark[i] = 2;
        None
    }
    let mut mark = vec![0; edges.len()];
    (0..edges.len()).find_map(|i| go(i, edges, &mut mark))
}

impl Ck<'_> {
    fn program(&mut self, items: Vec<(Item, Loc)>) {
        let origin = Loc::default();
        // 1. 상수와 타입 이름
        for (it, loc) in &items {
            match it {
                Item::Const(n, e) => {
                    let v = self.konst(e);
                    self.declare(n, Sym::Const(v), *loc);
                }
                Item::Enum(n, vs) => {
                    let mut names = vec![];
                    for (v, l) in vs {
                        if names.contains(v) {
                            self.err("E011", *l, format!("`{v}` 이(가) 두 번 나옴"));
                        }
                        names.push(v.clone());
                    }
                    if vs.is_empty() {
                        self.err("E013", *loc, "빈 enum");
                    }
                    self.declare(n, Sym::Enum(self.p.enums.len()), *loc);
                    self.p.enums.push(EnumD { name: n.clone(), variants: names });
                }
                _ => {}
            }
        }
        // 클립의 이름과 길이는 상태의 자리를 정하는 데 필요하다. 그림은 모두 읽은 뒤에 넣는다
        let anims: Vec<_> = items.iter().filter_map(|(it, l)| if let Item::Anim(a) = it { Some((a, *l)) } else { None }).collect();
        anims.iter().for_each(|(a, l)| self.anim(a, *l));

        // 2. 데이터 선언
        let mut palette: HashMap<char, u32> = COLORS.iter().map(|c| (c.1, c.2)).collect();
        for (it, _) in &items {
            if let Item::Palette(cs) = it {
                for (c, s, l) in cs {
                    if !c.is_lowercase() {
                        self.err("E007", *l, "팔레트 이름은 소문자 한 글자");
                    }
                    match color(s) {
                        Some(v) => drop(palette.insert(*c, v)),
                        None => drop(self.err("E018", *l, format!("모르는 색 #{s}"))),
                    }
                }
            }
        }
        let (mut games, mut ticks, mut starts, mut draws) = (0, vec![], 0, 0);
        for (it, loc) in &items {
            let loc = *loc;
            match it {
                Item::Game { title, w, h, scale, fps } => {
                    games += 1;
                    if !(16..=1920).contains(w) || !(16..=1080).contains(h) || !(1..=8).contains(scale) || !(10..=240).contains(fps) {
                        self.err("E013", loc, "screen 16~1920 x 16~1080, scale 1~8, fps 10~240");
                    }
                    (self.p.title, self.p.w, self.p.h, self.p.scale, self.p.fps) = (title.clone(), *w, *h, *scale, *fps);
                }
                Item::State(fs, saved) => {
                    for (p, init) in fs {
                        let ty = self.ty(&p.ty);
                        let init = self.initial(init, &ty, &p.name);
                        self.declare(&p.name, Sym::State(self.p.states.len()), p.loc);
                        self.p.states.push(StateD { name: p.name.clone(), ty, init, saved: *saved });
                        if *saved && self.p.anim(ty.kind).is_some() {
                            self.err("E014", p.loc, "애니메이션은 save 에 둘 수 없음").hint = "재생은 켤 때마다 처음부터다. state 에 둔다".into();
                        }
                        for (n, ty) in self.parts(&p.name, ty.kind) {
                            let init = fresh(&n);
                            self.p.states.push(StateD { name: n, ty, init, saved: false });
                        }
                    }
                }
                Item::Pool(n, cap, fs) => {
                    let c = self.konst(cap);
                    if !(1..=4096).contains(&c) {
                        self.err("E013", cap.loc, "풀 크기는 1~4096");
                    }
                    let mut fields: Vec<(String, Ty)> = vec![];
                    for f in fs {
                        let ty = self.ty(&f.ty);
                        if fields.iter().any(|x| x.0 == f.name) || f.name == "alive" || f.name == "id" {
                            self.err("E011", f.loc, format!("필드 `{}` 을(를) 쓸 수 없음 (중복 또는 alive/id)", f.name));
                        }
                        fields.push((f.name.clone(), ty));
                        fields.extend(self.parts(&f.name, ty.kind));
                    }
                    self.declare(n, Sym::Pool(self.p.pools.len()), loc);
                    self.p.pools.push(PoolD { name: n.clone(), cap: c.max(1), fields });
                }
                Item::Array(n, len, ty, init, konst) => {
                    let len_v = self.konst(len);
                    let ty = self.ty(ty);
                    if self.p.anim(ty.kind).is_some() {
                        self.err("E014", loc, "배열은 애니메이션을 재생할 수 없음").hint = "여럿이 따로 움직이면 pool 의 필드에 둔다".into();
                    }
                    if !(1..=65536).contains(&len_v) {
                        self.err("E013", len.loc, "배열 길이는 1~65536");
                    }
                    let len_v = len_v.clamp(1, 65536) as usize;
                    let vals: Vec<i64> = init.iter().map(|e| self.initial(e, &ty, n)).collect();
                    if vals.len() != 1 && vals.len() != len_v {
                        self.err("E013", loc, format!("초깃값 {}개, 길이 {len_v}", vals.len()));
                    }
                    let mut init = vals.clone();
                    init.resize(len_v, vals.first().copied().unwrap_or(0));
                    // 바뀌지 않는 data는 실제 값의 범위까지 좁혀서 증명에 쓴다
                    let ty = if *konst && ty.kind == Kind::Int { Ty { kind: ty.kind, lo: *init.iter().min().unwrap(), hi: *init.iter().max().unwrap() } } else { ty };
                    self.declare(n, Sym::Array(self.p.arrays.len()), loc);
                    self.p.arrays.push(ArrD { name: n.clone(), ty, init, konst: *konst });
                }
                Item::Map(n, rows) => {
                    let (w, h, cells) = self.grid(rows, loc, |_, c, _| c as i64);
                    self.declare(n, Sym::Map(self.p.maps.len()), loc);
                    self.p.maps.push(MapD { name: n.clone(), w, h, cells });
                }
                Item::Sprite(n, rows) => {
                    let (w, h, px) = self.grid(rows, loc, |ck, c, l| match (c, palette.get(&c)) {
                        ('.', _) => u32::MAX,
                        (_, Some(v)) => *v,
                        _ => {
                            ck.err("E018", l, format!("스프라이트 색 글자 `{c}` 을(를) 모름")).hint =
                                format!(". 투명, {}, 소문자는 palette 로 정의", COLORS.iter().map(|c| format!("{} {}", c.1, c.0)).collect::<Vec<_>>().join(", "));
                            0
                        }
                    });
                    self.declare(n, Sym::Sprite(self.p.sprites.len()), loc);
                    self.p.sprites.push(SpriteD { name: n.clone(), w, h, px });
                }
                Item::Picture(n, file, cut) => {
                    let cut: Vec<i64> = cut.iter().map(|e| self.konst(e)).collect();
                    let (w, h, px) = self.crop(file, &cut, loc).unwrap_or((1, 1, vec![0]));
                    self.declare(n, Sym::Sprite(self.p.sprites.len()), loc);
                    self.p.sprites.push(SpriteD { name: n.clone(), w, h, px });
                }
                Item::Music(n, kv) => {
                    let before = self.errs.len();
                    let mut m = MusicD { name: n.clone(), tempo: 120, volume: 30, voices: vec![] };
                    for (k, v) in kv {
                        let voice = match k.as_str() {
                            "square" => Some(Voice::Square),
                            "pulse" => Some(Voice::Pulse),
                            "triangle" => Some(Voice::Triangle),
                            "drum" => Some(Voice::Drum),
                            _ => None,
                        };
                        match (k.as_str(), v, voice) {
                            ("tempo" | "volume", Note::Num(e), _) => {
                                let v = self.konst(e);
                                let (slot, lo, hi) = if k == "tempo" { (&mut m.tempo, 30, 300) } else { (&mut m.volume, 0, 100) };
                                *slot = v.clamp(lo, hi);
                                if v < lo || v > hi {
                                    self.err("E013", e.loc, format!("{k}: {lo}~{hi}"));
                                }
                            }
                            (_, Note::Line(s, l), Some(kind)) => match score(s, kind == Voice::Drum) {
                                Ok(b) if b.is_empty() || b.len() > 1024 => drop(self.err("E013", *l, "악보 한 줄은 1~1024칸")),
                                Ok(b) => m.voices.push((kind, b)),
                                Err(w) => {
                                    self.err("E013", *l, format!("악보에서 `{w}` 을(를) 읽을 수 없음")).hint = if kind == Voice::Drum {
                                        "drum: k(킥) s(스네어) h(하이햇) .(쉼), 칸마다 띄어 쓴다".into()
                                    } else {
                                        "음 C4 C#4 Bb3 (옥타브 1~8), - 앞 음 이어 가기, . 쉼, | 마디 구분. 칸마다 띄어 쓴다".into()
                                    };
                                }
                            },
                            _ => {
                                self.err("E010", loc, format!("music 에 `{k}` 을(를) 이렇게 쓸 수 없음")).hint = "tempo: 수, volume: 수, square/pulse/triangle/drum: \"악보\"".into();
                            }
                        }
                    }
                    if m.voices.is_empty() && self.errs.len() == before {
                        self.err("E013", loc, "소리 줄이 없는 music");
                    }
                    self.declare(n, Sym::Music(self.p.musics.len()), loc);
                    self.p.musics.push(m);
                }
                Item::Sound(n, kv) => {
                    let mut s = SoundD { name: n.clone(), freq: 440, slide: 0, ms: 100, volume: 40, noise: 0 };
                    for (k, e) in kv {
                        let v = self.konst(e);
                        let (slot, lo, hi) = match k.as_str() {
                            "freq" => (&mut s.freq, 20, 8000),
                            "slide" => (&mut s.slide, -8000, 8000),
                            "ms" => (&mut s.ms, 5, 3000),
                            "volume" => (&mut s.volume, 0, 100),
                            "noise" => (&mut s.noise, 0, 100),
                            _ => {
                                self.err("E010", e.loc, format!("sound 에 `{k}` 이(가) 없음")).hint = "freq(Hz) slide(끝까지 변화량 Hz) ms volume(0~100) noise(0~100)".into();
                                continue;
                            }
                        };
                        *slot = v.clamp(lo, hi);
                        if v < lo || v > hi {
                            self.err("E013", e.loc, format!("{k}: {lo}~{hi}"));
                        }
                    }
                    self.declare(n, Sym::Sound(self.p.sounds.len()), loc);
                    self.p.sounds.push(s);
                }
                Item::Camera(c) => self.camera(c, loc),
                Item::Fn { name, params, ret, .. } => {
                    let params: Vec<_> = params.iter().map(|p| (p.name.clone(), self.ty(&p.ty))).collect();
                    let ret = self.ty(ret);
                    self.declare(name, Sym::Fn(self.p.fns.len()), loc);
                    let body = lit(0, ret.kind, loc);
                    self.p.fns.push(FnD { name: name.clone(), params, locals: vec![], ret, requires: vec![], ensures: vec![], body, loc });
                }
                Item::Action { name, params, .. } => {
                    let params: Vec<_> = params.iter().map(|p| (p.name.clone(), self.ty(&p.ty))).collect();
                    self.declare(name, Sym::Action(self.p.actions.len()), loc);
                    self.p.actions.push(ActD { name: name.clone(), params, requires: vec![], body: Body::default(), loc });
                }
                Item::System { name, .. } => self.declare(name, Sym::System, loc),
                Item::Tick(v) => ticks.push((v.clone(), loc)),
                Item::Start(_) => starts += 1,
                Item::Draw(_) => draws += 1,
                _ => {}
            }
        }
        for (n, what) in [(games, "game"), (ticks.len(), "tick"), (draws, "draw")] {
            if n != 1 {
                self.err("E024", origin, format!("`{what}` 선언은 정확히 하나여야 함 (지금 {n}개)"));
            }
        }
        if starts > 1 {
            self.err("E024", origin, "`start` 선언은 하나까지");
        }

        anims.iter().enumerate().for_each(|(i, (a, _))| self.pictures(i, a));
        let cameras: Vec<_> = items.iter().filter_map(|(it, l)| if let Item::Camera(c) = it { Some((c, *l)) } else { None }).collect();
        cameras.iter().enumerate().for_each(|(i, c)| self.window(i, c.0));
        for (it, loc) in &items {
            if let Item::Tiles(t) = it {
                let n = self.p.layers.len();
                self.layer(t, *loc);
                if self.p.layers.len() == n {
                    // 잘못 적은 것도 자리는 갖는다. 뒤에서 그 이름을 쓸 때 번호가 어긋나지 않는다
                    self.p.layers.push(LayerD { name: t.name.clone(), grid: Grid::Map(0), w: 1, h: 1, right: [1, 0], down: [0, 1], kinds: vec![], text: String::new() });
                }
            }
        }

        // 3. 본문
        let (mut fi, mut ai) = (0, 0);
        let mut fn_edges = vec![];
        let mut act_cx: Vec<Cx> = vec![];
        let mut systems: Vec<(SysD, Cx, Names)> = vec![];
        let mut start_cx = None;
        for (it, loc) in &items {
            let loc = *loc;
            match it {
                Item::Fn { requires, ensures, body, .. } => {
                    let mut cx = Cx::new(Mode::Pure);
                    let (params, ret) = (self.p.fns[fi].params.clone(), self.p.fns[fi].ret);
                    for (n, t) in &params {
                        self.bind(&mut cx, n, Local { name: n.clone(), ty: Some(*t), pool: None }, false, loc);
                    }
                    cx.locals.push(Local { name: "result".into(), ty: Some(ret), pool: None });
                    cx.mutable.push(false);
                    let req = requires.iter().map(|e| self.want(&mut cx, e, Kind::Bool, "requires")).collect();
                    let body = self.want(&mut cx, body, ret.kind, "fn 결과");
                    cx.scope.push(("result".into(), params.len()));
                    let ens = ensures.iter().map(|e| self.want(&mut cx, e, Kind::Bool, "ensures")).collect();
                    let f = &mut self.p.fns[fi];
                    (f.requires, f.ensures, f.body, f.locals) = (req, ens, body, cx.locals);
                    fn_edges.push(cx.fn_calls);
                    fi += 1;
                }
                Item::Action { requires, body, .. } => {
                    let mut cx = Cx::new(Mode::Act);
                    for (n, t) in self.p.actions[ai].params.clone() {
                        self.bind(&mut cx, &n, Local { name: n.clone(), ty: Some(t), pool: None }, false, loc);
                    }
                    let req = requires.iter().map(|e| self.want(&mut cx, e, Kind::Bool, "requires")).collect();
                    let stmts = self.block(&mut cx, body);
                    let a = &mut self.p.actions[ai];
                    a.requires = req;
                    a.body = Body { locals: cx.locals.clone(), stmts };
                    act_cx.push(cx);
                    ai += 1;
                }
                Item::System { name, when, writes, body } => {
                    let mut cx = Cx::new(Mode::Act);
                    let when = when.as_ref().map(|e| self.want(&mut cx, e, Kind::Bool, "when"));
                    let mut stmts = self.block(&mut cx, body);
                    if let Some(c) = when {
                        let loc = c.loc;
                        stmts = vec![St { k: S::If(c, stmts, vec![]), loc }];
                    }
                    let body = Body { locals: cx.locals.clone(), stmts };
                    systems.push((SysD { name: name.clone(), body, loc }, cx, writes.clone()));
                }
                Item::Start(b) => {
                    let mut cx = Cx::new(Mode::Act);
                    let stmts = self.block(&mut cx, b);
                    self.p.start = Body { locals: cx.locals.clone(), stmts };
                    start_cx = Some(cx);
                }
                Item::Draw(b) => {
                    let mut cx = Cx::new(Mode::Draw);
                    let stmts = self.block(&mut cx, b);
                    self.p.draw = Body { locals: cx.locals, stmts };
                }
                _ => {}
            }
        }

        // 엔진이 만드는 것들
        let follow = self.follow(&cameras, start_cx.as_mut());
        let play = self.play(&anims);

        // 4. 재귀 금지, action을 거친 효과
        if let Some(i) = cycle(&fn_edges) {
            let (n, l) = (self.p.fns[i].name.clone(), self.p.fns[i].loc);
            self.err("E025", l, format!("fn `{n}` 이(가) 자기 자신을 부름")).hint = "재귀는 없다. 모든 틱이 반드시 끝나도록 for 를 쓴다.".into();
            return;
        }
        let edges: Vec<Vec<usize>> = act_cx.iter().map(|c| c.calls.iter().map(|x| x.0).collect()).collect();
        if let Some(i) = cycle(&edges) {
            let (n, l) = (self.p.actions[i].name.clone(), self.p.actions[i].loc);
            self.err("E025", l, format!("action `{n}` 이(가) 자기 자신을 부름")).hint = "재귀는 없다. 모든 틱이 반드시 끝나도록 for 를 쓴다.".into();
            return;
        }
        let mut eff: Vec<(BTreeSet<String>, BTreeSet<usize>)> = act_cx.iter().map(|c| (c.writes.clone(), c.spawns.clone())).collect();
        for _ in 0..eff.len() {
            for i in 0..eff.len() {
                for j in &edges[i] {
                    let (w, s) = eff[*j].clone();
                    eff[i].0.extend(w);
                    eff[i].1.extend(s);
                }
            }
        }
        let all = act_cx.iter().chain(systems.iter().map(|s| &s.1)).chain(start_cx.iter());
        let mut clash = vec![];
        for (a, open, loc) in all.flat_map(|c| &c.calls) {
            if let Some(p) = open.iter().find(|p| eff[*a].1.contains(p)) {
                clash.push((*a, *p, *loc));
            }
        }
        for (a, p, loc) in clash {
            let m = format!("{0} 을(를) 도는 중에 {0} 을(를) spawn/clear 하는 action `{1}` 을(를) 부름", self.p.pools[p].name, self.p.actions[a].name);
            self.err("E022", loc, m).hint = "반복이 끝난 뒤에 부른다".into();
        }
        for (s, cx, listed) in &systems {
            let mut need = cx.writes.clone();
            for c in &cx.calls {
                need.extend(eff[c.0].0.iter().cloned());
            }
            let listed_set: BTreeSet<String> = listed.iter().map(|x| x.0.clone()).collect();
            if need != listed_set {
                let miss: Vec<_> = need.difference(&listed_set).cloned().collect();
                let extra: Vec<_> = listed_set.difference(&need).cloned().collect();
                let mut m = format!("system {} 의 writes 가 실제와 다름.", s.name);
                if !miss.is_empty() {
                    m += &format!(" 빠짐: {}.", miss.join(", "));
                }
                if !extra.is_empty() {
                    m += &format!(" 실제로는 안 바꿈: {}.", extra.join(", "));
                }
                let fix = need.iter().cloned().collect::<Vec<_>>().join(", ");
                self.err("E020", s.loc, m).hint =
                    if need.is_empty() { "`writes` 를 지운다. 소리나 음악만 내는 system 이 아니면 할 일이 없는 것이다".into() } else { format!("writes {fix}") };
            }
        }

        // 5. tick 순서
        if let Some((order, loc)) = ticks.first() {
            for (n, l) in order {
                match systems.iter().position(|s| s.0.name == *n) {
                    Some(i) => {
                        let s = systems.remove(i);
                        self.p.systems.push(s.0);
                    }
                    None => drop(self.err("E026", *l, format!("tick 의 `{n}` 은(는) 없는 system 이거나 두 번 나옴"))),
                }
            }
            for (s, ..) in systems {
                self.err("E026", *loc, format!("system `{}` 이(가) tick 순서에 없음", s.name));
            }
        }
        // 장은 틱의 맨 앞에서 넘어간다. 그래야 모든 system 이 같은 소식(fresh, ended)을 본다
        self.p.systems.splice(0..0, play);
        // 카메라는 게임이 다 움직인 뒤에 간다
        self.p.systems.extend(follow);

        // 6. 명세
        for (it, loc) in &items {
            if let Item::Intent { id, text, manual } = it {
                if self.p.intents.iter().any(|i| i.id == *id) {
                    self.err("E011", *loc, format!("intent `{id}` 이(가) 두 번 나옴"));
                }
                self.p.intents.push(IntentD { id: id.clone(), text: text.clone(), manual: *manual, loc: *loc });
            }
        }
        let mut names = BTreeSet::new();
        for (it, loc) in &items {
            let loc = *loc;
            let (name, intents) = match it {
                Item::Rule { name, intents, .. } | Item::Goal { name, intents, .. } | Item::Scenario { name, intents, .. } => (name, intents),
                _ => continue,
            };
            if !names.insert(name.clone()) {
                self.err("E011", loc, format!("명세 `{name}` 이(가) 두 번 나옴"));
            }
            for (i, l) in intents {
                if !self.p.intents.iter().any(|x| x.id == *i) {
                    self.err("E010", *l, format!("intent `{i}` 이(가) 없음"));
                }
            }
            let ids: Vec<String> = intents.iter().map(|i| i.0.clone()).collect();
            let mut cx = Cx::new(Mode::Pure);
            match it {
                Item::Rule { rule, text, .. } => {
                    let (kind, e) = match rule {
                        RuleX::Always(e) => (RuleKind::Always, e),
                        RuleX::Step(e) => {
                            cx.old_ok = true;
                            (RuleKind::Step, e)
                        }
                        RuleX::Each(v, p, e) => {
                            let Some(pool) = self.pool(&cx, p, loc) else { continue };
                            self.bind(&mut cx, v, Local { name: v.clone(), ty: None, pool: Some(pool) }, false, loc);
                            (RuleKind::Each(pool), e)
                        }
                    };
                    let e = self.want(&mut cx, e, Kind::Bool, "규칙");
                    let mut old = false;
                    e.walk(&mut |x| old |= matches!(x.k, K::Old(_)));
                    if let (RuleKind::Each(_), Some(l)) = (kind, cell(&self.p, &e)) {
                        self.err("E029", l, "each 규칙에서는 array 의 칸을 바로 읽을 수 없음").hint = "원소의 필드, state, count, data, map 으로 쓴다. 배열 내용이 필요하면 필드에 복사해 둔다.".into();
                    }
                    if let Some((l, why)) = untracked(&self.p, &e) {
                        self.err("E030", l, format!("증명기가 따라갈 수 없는 집계라서 규칙에 쓸 수 없음: {why}")).hint = crate::help::hint("E030").into();
                    }
                    if kind == RuleKind::Step && !old {
                        self.err("E027", loc, "step 규칙에 old(...) 가 없음").hint = "변화가 아니라 상태에 대한 규칙이면 always 를 쓴다".into();
                    }
                    self.p.rules.push(RuleD { name: name.clone(), intents: ids, kind, locals: cx.locals, e, text: text.clone(), loc });
                }
                Item::Goal { reach, within, toward, text, .. } => {
                    let reach = self.want(&mut cx, reach, Kind::Bool, "reach");
                    let toward = toward.as_ref().map(|e| self.want(&mut cx, e, Kind::Int, "toward"));
                    let within = self.konst(within);
                    if !(1..=216_000).contains(&within) {
                        self.err("E013", loc, "within 은 1~216000 틱");
                    }
                    self.p.goals.push(GoalD { name: name.clone(), intents: ids, locals: cx.locals, reach, within, toward, text: text.clone(), loc });
                }
                Item::Scenario { steps, text, .. } => {
                    let mut out = vec![];
                    let mask = |c: &mut Ck<'_>, ks: &[Ex]| ks.iter().fold(0u16, |m, k| m | 1 << c.key(k));
                    let mut expects = 0;
                    cx.scenario = true;
                    for (s, l) in steps {
                        let a = match s {
                            Step::Seed(n) => Act::Seed(*n),
                            Step::Press(ks) => Act::Press(mask(self, ks)),
                            Step::Hold(ks, n) => Act::Hold(mask(self, ks), self.konst(n)),
                            Step::Mouse(x, y) => Act::Mouse(self.konst(x), self.konst(y)),
                            Step::Wait(n) => Act::Wait(self.konst(n)),
                            Step::Restart => Act::Restart,
                            Step::Expect(e) => {
                                expects += 1;
                                Act::Expect(self.want(&mut cx, e, Kind::Bool, "expect"))
                            }
                        };
                        out.push((a, *l));
                    }
                    if expects == 0 {
                        self.err("E028", loc, format!("scenario `{name}` 에 expect 가 없음")).hint = "확인하는 것이 없는 시나리오는 아무것도 보증하지 않는다".into();
                    }
                    self.p.scenarios.push(ScenarioD { name: name.clone(), intents: ids, locals: cx.locals, steps: out, text: text.clone(), loc });
                }
                _ => {}
            }
        }
        self.vocabulary(&items);
    }

    fn show_ty(&self, t: &Ty) -> String {
        match t.kind {
            Kind::Int => format!("int[{} to {}]", t.lo, t.hi),
            k => self.kind_name(k),
        }
    }

    /// 명세 문장이 쓰는 이름마다 그 뜻을 모은다. fn이 쓰는 이름까지 따라간다.
    fn vocabulary(&mut self, items: &[(Item, Loc)]) {
        let fns: Vec<&String> = items.iter().filter_map(|x| if let Item::Fn { text, .. } = &x.0 { Some(text) } else { None }).collect();
        let mut todo: Vec<String> = vec![];
        for (it, _) in items {
            if let Item::Rule { text, .. } | Item::Goal { text, .. } | Item::Scenario { text, .. } = it {
                todo.push(text.clone());
            }
        }
        while let Some(t) = todo.pop() {
            // 엔진이 가진 값(view.x)의 뜻은 점 앞의 이름에 있다
            for w in t.split(' ').flat_map(|w| [Some(w), w.split_once('.').map(|w| w.0)]).flatten() {
                // 게임의 enum(Mode.Win)은 예전부터 적지 않았다. 적으면 이미 승인된 명세가 바뀐 것으로 보인다
                let old = matches!(self.syms.get(w), Some(Sym::Enum(i)) if self.p.anim(Kind::Enum(*i)).is_none());
                if self.p.vocab.contains_key(w) || old && !t.split(' ').any(|x| x == w) {
                    continue;
                }
                let join = |v: &[i64]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(",");
                let meaning = match self.syms.get(w) {
                    Some(Sym::Const(v)) => v.to_string(),
                    Some(Sym::State(i)) => {
                        let d = &self.p.states[*i];
                        // `look.frame == 1` 의 뜻은 클립들이 정한다
                        todo.extend(self.p.anim(d.ty.kind).map(|a| a.name.clone()));
                        format!("{}{}", self.show_ty(&d.ty), if d.saved { " (꺼도 남음)" } else { "" })
                    }
                    Some(Sym::Camera(i)) => self.p.cameras[*i].text.clone(),
                    Some(Sym::Layer(i)) => {
                        todo.push(self.p.layers[*i].text.clone());
                        self.p.layers[*i].text.clone()
                    }
                    Some(Sym::Sprite(i)) => format!("{}x{} 그림", self.p.sprites[*i].w, self.p.sprites[*i].h),
                    Some(Sym::Enum(i)) => match self.p.anim(Kind::Enum(*i)) {
                        Some(a) => {
                            todo.push(a.text.clone());
                            a.text.clone()
                        }
                        None => self.p.enums[*i].variants.join(", "),
                    },
                    Some(Sym::Pool(i)) => {
                        let d = &self.p.pools[*i];
                        let fs: Vec<_> = d.fields.iter().filter(|f| !made(&f.0)).map(|f| format!("{}: {}", f.0, self.show_ty(&f.1))).collect();
                        format!("최대 {}개 {{ {} }}", d.cap, fs.join(", "))
                    }
                    Some(Sym::Array(i)) => {
                        let d = &self.p.arrays[*i];
                        if d.konst {
                            join(&d.init)
                        } else {
                            format!("{}개의 {}", d.init.len(), self.show_ty(&d.ty))
                        }
                    }
                    Some(Sym::Map(i)) => {
                        let d = &self.p.maps[*i];
                        let cs: Vec<char> = d.cells.iter().map(|c| char::from_u32(*c as u32).unwrap_or('?')).collect();
                        cs.chunks(d.w as usize).map(|r| r.iter().collect::<String>()).collect::<Vec<_>>().join("/")
                    }
                    Some(Sym::Fn(i)) => {
                        todo.push(fns[*i].clone());
                        fns[*i].clone()
                    }
                    _ => continue,
                };
                self.p.vocab.insert(w.to_string(), meaning);
            }
        }
    }

    fn initial(&mut self, e: &Ex, ty: &Ty, name: &str) -> i64 {
        let v = match ty.kind {
            Kind::Int => self.konst(e),
            _ => {
                let mut cx = Cx::new(Mode::Pure);
                let x = self.want(&mut cx, e, ty.kind, name);
                match x.k {
                    K::Lit(n) => n,
                    _ => {
                        self.err("E012", e.loc, "초깃값은 상수여야 함");
                        0
                    }
                }
            }
        };
        if ty.kind == Kind::Int && (v < ty.lo || v > ty.hi) {
            self.err("E013", e.loc, format!("{name}: 초깃값 {v} 이(가) 범위 {} to {} 밖", ty.lo, ty.hi));
        }
        v
    }

    fn grid<T>(&mut self, rows: &Names, loc: Loc, mut f: impl FnMut(&mut Self, char, Loc) -> T) -> (i64, i64, Vec<T>) {
        let w = rows.first().map_or(0, |r| r.0.chars().count());
        if w == 0 {
            self.err("E013", loc, "빈 그림");
        }
        let mut v = vec![];
        for (r, l) in rows {
            if r.chars().count() != w {
                self.err("E013", *l, format!("줄 길이 {} (첫 줄은 {w})", r.chars().count()));
            }
            for c in r.chars() {
                v.push(f(self, c, *l));
            }
        }
        (w as i64, rows.len() as i64, v)
    }
}
