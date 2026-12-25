//! IR: 이름과 타입이 모두 풀린 프로그램. 검증기(vc.rs)와 코드 생성기(code.rs)가 똑같이 이것을 읽는다.

use crate::diag::Loc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Int,
    Bool,
    Enum(usize),
    /// 이미 오류가 난 식 (연쇄 오류를 막는다)
    Bad,
}

/// 저장 타입. bool은 0..1, enum은 0..n-1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ty {
    pub kind: Kind,
    pub lo: i64,
    pub hi: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
    Implies,
}

#[derive(Clone, Debug)]
pub struct E {
    pub k: K,
    pub kind: Kind,
    pub loc: Loc,
}

#[derive(Clone, Debug)]
pub enum K {
    Lit(i64),
    State(usize),
    Local(usize),
    /// 풀 원소가 담긴 지역 슬롯, 필드 번호
    Field(usize, usize),
    Alive(usize),
    Id(usize),
    Arr(usize, Box<E>),
    Map(usize, Box<E>, Box<E>),
    Count(usize),
    Held(u8),
    Pressed(u8),
    MouseX,
    MouseY,
    Bin(Op, Box<E>, Box<E>),
    Not(Box<E>),
    Neg(Box<E>),
    Abs(Box<E>),
    Min(Box<E>, Box<E>),
    Max(Box<E>, Box<E>),
    If(Box<E>, Box<E>, Box<E>),
    Rand(Box<E>, Box<E>),
    Call(usize, Vec<E>),
    /// 풀, 원소 슬롯, 조건
    Any(usize, usize, Box<E>),
    Old(Box<E>),
}

#[derive(Clone, Debug)]
pub struct St {
    pub k: S,
    pub loc: Loc,
}

#[derive(Clone, Debug)]
pub enum S {
    /// let과 var. var면 타입이 있다.
    Let(usize, Option<Ty>, E),
    SetLocal(usize, E),
    SetState(usize, E),
    SetField(usize, usize, E),
    SetArr(usize, E, E),
    Fill(usize, E),
    If(E, Vec<St>, Vec<St>),
    Match(E, Vec<(Vec<i64>, Vec<St>)>),
    ForPool { slot: usize, pool: usize, keep: Vec<E>, body: Vec<St> },
    ForRange { slot: usize, lo: E, hi: E, keep: Vec<E>, body: Vec<St> },
    Spawn(usize, Vec<E>, Vec<St>),
    Kill(usize),
    Clear(usize),
    Assert(E),
    Assume(E, String),
    Do(usize, Vec<E>),
    Play(usize),
    Draw(Draw, Vec<E>, Vec<Part>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Draw {
    Background,
    Rect,
    Frame,
    Circle,
    Line,
    Image(usize),
    Text,
    Centered,
}

#[derive(Clone, Debug)]
pub enum Part {
    Lit(String),
    Num(E),
}

#[derive(Clone, Debug)]
pub struct Local {
    pub name: String,
    pub ty: Option<Ty>,
    pub pool: Option<usize>,
}

#[derive(Clone, Debug, Default)]
pub struct Body {
    pub locals: Vec<Local>,
    pub stmts: Vec<St>,
}

#[derive(Clone, Debug)]
pub struct EnumD {
    pub name: String,
    pub variants: Vec<String>,
}
#[derive(Clone, Debug)]
pub struct StateD {
    pub name: String,
    pub ty: Ty,
    pub init: i64,
}
#[derive(Clone, Debug)]
pub struct PoolD {
    pub name: String,
    pub cap: i64,
    pub fields: Vec<(String, Ty)>,
}
#[derive(Clone, Debug)]
pub struct ArrD {
    pub name: String,
    pub ty: Ty,
    pub init: Vec<i64>,
    pub konst: bool,
}
#[derive(Clone, Debug)]
pub struct MapD {
    pub name: String,
    pub w: i64,
    pub h: i64,
    pub cells: Vec<i64>,
}
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct SpriteD {
    pub name: String,
    pub w: i64,
    pub h: i64,
    /// 투명은 u32::MAX
    pub px: Vec<u32>,
}
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct SoundD {
    pub name: String,
    pub freq: i64,
    pub slide: i64,
    pub ms: i64,
    pub volume: i64,
    pub noise: i64,
}
#[derive(Clone, Debug)]
pub struct FnD {
    pub name: String,
    pub params: Vec<(String, Ty)>,
    /// 매개변수, result, 그 밖(any의 원소) 순서
    pub locals: Vec<Local>,
    pub ret: Ty,
    pub requires: Vec<E>,
    pub ensures: Vec<E>,
    pub body: E,
    pub loc: Loc,
}
#[derive(Clone, Debug)]
pub struct ActD {
    pub name: String,
    pub params: Vec<(String, Ty)>,
    pub requires: Vec<E>,
    pub body: Body,
    pub loc: Loc,
}
#[derive(Clone, Debug)]
pub struct SysD {
    pub name: String,
    pub body: Body,
    pub loc: Loc,
}
#[derive(Clone, Debug)]
pub struct IntentD {
    pub id: String,
    pub text: String,
    pub manual: bool,
    pub loc: Loc,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleKind {
    Always,
    Step,
    /// 풀 원소마다 (원소 슬롯은 0)
    Each(usize),
}
#[derive(Clone, Debug)]
pub struct RuleD {
    pub name: String,
    pub intents: Vec<String>,
    pub kind: RuleKind,
    pub locals: Vec<Local>,
    pub e: E,
    pub text: String,
    pub loc: Loc,
}
#[derive(Clone, Debug)]
pub struct GoalD {
    pub name: String,
    pub intents: Vec<String>,
    pub locals: Vec<Local>,
    pub reach: E,
    pub within: i64,
    pub toward: Option<E>,
    pub text: String,
    pub loc: Loc,
}
#[derive(Clone, Debug)]
pub enum Act {
    Seed(i64),
    Press(u16),
    Hold(u16, i64),
    Mouse(i64, i64),
    Wait(i64),
    Expect(E),
}
#[derive(Clone, Debug)]
pub struct ScenarioD {
    pub name: String,
    pub intents: Vec<String>,
    pub locals: Vec<Local>,
    pub steps: Vec<(Act, Loc)>,
    pub text: String,
    pub loc: Loc,
}

#[derive(Clone, Debug, Default)]
pub struct Program {
    pub title: String,
    pub w: i64,
    pub h: i64,
    pub scale: i64,
    pub fps: i64,
    pub enums: Vec<EnumD>,
    pub states: Vec<StateD>,
    pub pools: Vec<PoolD>,
    pub arrays: Vec<ArrD>,
    pub maps: Vec<MapD>,
    pub sprites: Vec<SpriteD>,
    pub sounds: Vec<SoundD>,
    pub fns: Vec<FnD>,
    pub actions: Vec<ActD>,
    /// tick 순서
    pub systems: Vec<SysD>,
    pub start: Body,
    pub draw: Body,
    pub intents: Vec<IntentD>,
    pub rules: Vec<RuleD>,
    pub goals: Vec<GoalD>,
    pub scenarios: Vec<ScenarioD>,
    /// 명세에 나오는 이름의 뜻 (상수 값, 타입, fn 정의)
    pub vocab: std::collections::BTreeMap<String, String>,
}

pub const KEYS: [&str; 9] = ["Left", "Right", "Up", "Down", "A", "B", "Start", "Select", "Click"];

impl Program {
    /// 값을 사람이 읽는 꼴로
    pub fn show(&self, kind: Kind, v: i64) -> serde_json::Value {
        match kind {
            Kind::Bool => (v != 0).into(),
            Kind::Enum(e) => match self.enums[e].variants.get(v as usize) {
                Some(n) => n.clone().into(),
                None => v.into(),
            },
            _ => v.into(),
        }
    }
}

impl E {
    /// 이 식이 읽는 것들을 모두 방문한다.
    pub fn walk(&self, f: &mut dyn FnMut(&E)) {
        f(self);
        match &self.k {
            K::Arr(_, a) | K::Not(a) | K::Neg(a) | K::Abs(a) | K::Any(_, _, a) | K::Old(a) => a.walk(f),
            K::Map(_, a, b) | K::Bin(_, a, b) | K::Min(a, b) | K::Max(a, b) | K::Rand(a, b) => {
                a.walk(f);
                b.walk(f);
            }
            K::If(a, b, c) => {
                a.walk(f);
                b.walk(f);
                c.walk(f);
            }
            K::Call(_, v) => v.iter().for_each(|e| e.walk(f)),
            _ => {}
        }
    }
}

/// 식의 값이 가질 수 있는 구간 (어림). 지역 변수의 구간은 `loc`에서 읽는다.
pub fn bounds(p: &Program, e: &E, loc: &[(i128, i128)], names: &[Local]) -> (i128, i128) {
    let b = |e: &E| bounds(p, e, loc, names);
    let ty = |t: &Ty| (t.lo as i128, t.hi as i128);
    match &e.k {
        K::Lit(n) => (*n as i128, *n as i128),
        K::State(i) => ty(&p.states[*i].ty),
        K::Local(i) => loc[*i],
        K::Field(s, f) => ty(&p.pools[names[*s].pool.unwrap()].fields[*f].1),
        K::Id(s) => (0, p.pools[names[*s].pool.unwrap()].cap as i128 - 1),
        K::Arr(a, _) => ty(&p.arrays[*a].ty),
        K::Map(m, ..) => {
            let c = &p.maps[*m].cells;
            (*c.iter().min().unwrap() as i128, *c.iter().max().unwrap() as i128)
        }
        K::Count(q) => (0, p.pools[*q].cap as i128),
        K::MouseX => (0, p.w as i128 - 1),
        K::MouseY => (0, p.h as i128 - 1),
        K::Call(f, _) => ty(&p.fns[*f].ret),
        K::Neg(a) => {
            let a = b(a);
            (-a.1, -a.0)
        }
        K::Abs(a) => {
            let (l, h) = b(a);
            (if l <= 0 && h >= 0 { 0 } else { l.abs().min(h.abs()) }, l.abs().max(h.abs()))
        }
        K::Min(x, y) => {
            let (x, y) = (b(x), b(y));
            (x.0.min(y.0), x.1.min(y.1))
        }
        K::Max(x, y) => {
            let (x, y) = (b(x), b(y));
            (x.0.max(y.0), x.1.max(y.1))
        }
        K::If(_, x, y) => {
            let (x, y) = (b(x), b(y));
            (x.0.min(y.0), x.1.max(y.1))
        }
        K::Rand(x, y) => (b(x).0, b(y).1),
        K::Old(x) => b(x),
        K::Bin(op, x, y) => {
            let (x, y) = (b(x), b(y));
            match op {
                Op::Add => (x.0 + y.0, x.1 + y.1),
                Op::Sub => (x.0 - y.1, x.1 - y.0),
                Op::Mul => mul_range(x, y),
                Op::Div => div_range(x, y),
                Op::Mod => (0, (y.1 - 1).max(0)),
                _ => (0, 1),
            }
        }
        _ => (0, 1),
    }
}

pub fn mul_range(x: (i128, i128), y: (i128, i128)) -> (i128, i128) {
    let c = [x.0 * y.0, x.0 * y.1, x.1 * y.0, x.1 * y.1];
    (*c.iter().min().unwrap(), *c.iter().max().unwrap())
}

/// 나누는 수는 1 이상이라고 본다 (그렇지 않으면 따로 의무가 실패한다).
pub fn div_range(x: (i128, i128), y: (i128, i128)) -> (i128, i128) {
    let (a, b) = (y.0.max(1), y.1.max(1));
    let c = [x.0.div_euclid(a), x.0.div_euclid(b), x.1.div_euclid(a), x.1.div_euclid(b)];
    (*c.iter().min().unwrap(), *c.iter().max().unwrap())
}
