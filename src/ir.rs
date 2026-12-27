//! IR: 이름과 타입이 모두 풀린 프로그램. 검증기(vc.rs)와 코드 생성기(code.rs)가 똑같이 이것을 읽는다.

use crate::diag::Loc;
use std::collections::BTreeSet;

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
    /// 지금 흐르는 배경 음악이 이것인가. scenario 에서만 쓴다
    Playing(usize),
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
    Agg(Box<Agg>),
    Old(Box<E>),
}

/// 풀이나 수의 범위를 돌며 모으는 식: any, all, count, sum
#[derive(Clone, Debug)]
pub struct Agg {
    pub how: How,
    pub over: Over,
    /// 원소 또는 첨자가 담기는 지역 슬롯
    pub slot: usize,
    pub body: E,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    Any,
    All,
    Count,
    Sum,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Over {
    Pool(usize),
    /// 양 끝을 포함하는 상수 범위
    Range(i64, i64),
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
    ForPool {
        slot: usize,
        pool: usize,
        keep: Vec<E>,
        body: Vec<St>,
    },
    ForRange {
        slot: usize,
        lo: E,
        hi: E,
        keep: Vec<E>,
        body: Vec<St>,
    },
    Spawn(usize, Vec<E>, Vec<St>),
    Kill(usize),
    Clear(usize),
    Assert(E),
    Assume(E, String),
    Do(usize, Vec<E>),
    Play(usize),
    /// 배경 음악을 바꾼다. None이면 끈다
    Music(Option<usize>),
    Draw(Draw, Vec<E>, Vec<Part>),
    /// 안의 문장들을 한 가지 뜻으로 묶는다
    Scope(Scope, Vec<E>, Vec<St>),
}

/// 묶음의 뜻. 묶음마다 앞의 식들이 하나의 값씩 준다. 상태에는 아무 일도 하지 않는다
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Scope {
    /// 문장 하나를 엔진이 여럿으로 풀어 쓴 것
    Made,
    /// 세계의 좌표로 그린다: (왼쪽 위의 x, y). 화면의 이 네모(x, y, 폭, 높이) 안에만
    View([i16; 4]),
    /// 안의 그림들을 (층, 깊이, 그린 순서)로 줄 세운다
    Sorted,
    /// (깊이)
    Depth,
    /// (층)
    Layer,
    /// (색, 켜졌는가) 안의 그림들을 한 색으로
    Flash,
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
    /// 타일 층 (x, y)
    Tiles(usize),
    /// 애니메이션의 한 장 (x, y, 뒤집기, 그림 번호 * 2 + 뒤집기)
    Pick,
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
    /// 게임을 꺼도 남는다. 다시 켤 때는 범위 안의 어떤 값이든 될 수 있다
    pub saved: bool,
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
/// 배경 음악. 한 칸은 16분음표 하나다.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct MusicD {
    pub name: String,
    pub tempo: i64,
    pub volume: i64,
    pub voices: Vec<(Voice, Vec<Beat>)>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Voice {
    Square,
    Pulse,
    Triangle,
    Drum,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Beat {
    Rest,
    /// 앞 음을 이어 간다
    Hold,
    /// MIDI 번호 (가운데 도 C4 = 60)
    Note(u8),
    /// k 킥, s 스네어, h 하이햇
    Hit(char),
}
/// 카메라. 자리는 엔진이 만든 상태에 있다
#[derive(Clone, Debug)]
pub struct CameraD {
    pub name: String,
    /// x 의 state 번호. 다음이 y, 흔들리면 그다음이 흔들림의 x, y, 시계
    pub at: usize,
    pub shakes: bool,
    /// 화면에서 보이는 자리: x, y, 폭, 높이
    pub window: [i16; 4],
    pub text: String,
}
/// 애니메이션: 클립의 이름들이 enum 하나다. 그 타입의 state 와 풀의 필드는 재생을 함께 갖는다
#[derive(Clone, Debug)]
pub struct AnimD {
    pub name: String,
    /// enum 의 번호
    pub of: usize,
    pub w: i64,
    pub h: i64,
    /// 가장 긴 클립의 장 수. 표는 클립마다 이만큼씩이다
    pub frames: i64,
    /// 가장 오래 머무는 장의 틱
    pub most: i64,
    /// 표들(arrays 의 번호). 장마다: 그림 * 2 + 뒤집기, 머무는 틱
    pub pic: usize,
    pub len: usize,
    /// 클립마다: 마지막 장, 한 번만 도는가
    pub last: usize,
    pub once: usize,
    pub text: String,
}
/// 재생에 필요한 칸은 쓰는 게임에서만 만든다
#[derive(Clone, Copy, Debug, Default)]
pub struct Uses {
    pub speed: bool,
    pub flash: bool,
    pub blink: bool,
}
impl Program {
    /// 이 종류의 값이 애니메이션인가
    pub fn anim(&self, k: Kind) -> Option<&AnimD> {
        self.anims.iter().find(|a| Kind::Enum(a.of) == k)
    }
}

/// 타일 층: 격자의 글자나 값마다 그림. 여러 층이 같은 격자를 나누어 그릴 수 있다
#[derive(Clone, Debug)]
pub struct LayerD {
    pub name: String,
    pub grid: Grid,
    pub w: i64,
    pub h: i64,
    /// 오른쪽으로 한 칸, 아래로 한 칸 갔을 때의 거리 (x, y)
    pub right: [i64; 2],
    pub down: [i64; 2],
    pub kinds: Vec<TileD>,
    pub text: String,
}
impl LayerD {
    pub fn square(&self) -> bool {
        self.right[1] == 0 && self.down[0] == 0
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Grid {
    Map(usize),
    /// 게임이 바꿀 수 있는 배열
    Array(usize),
}
#[derive(Clone, Debug)]
pub struct TileD {
    pub id: i64,
    /// 여럿이면 칸의 (x + y) 번째를 돌아가며
    pub pics: Vec<Pic>,
    pub solid: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Pic {
    Sprite(usize),
    /// 칸을 한 색으로 채운다
    Color(u32),
}
/// 엔진이 만든 이름인가. 게임이 지은 이름에는 점도 괄호도 없다
pub fn made(name: &str) -> bool {
    name.contains(['.', '('])
}
/// AI 에게 보일 값인가. 엔진이 가진 것 가운데는 애니메이션의 몇 번째 장인지만 보인다
pub fn shown(name: &str) -> bool {
    !made(name) || name.ends_with(".frame")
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
    Restart,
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
    pub musics: Vec<MusicD>,
    pub cameras: Vec<CameraD>,
    pub layers: Vec<LayerD>,
    pub anims: Vec<AnimD>,
    pub uses: Uses,
    pub fns: Vec<FnD>,
    pub actions: Vec<ActD>,
    /// tick 순서
    pub systems: Vec<SysD>,
    pub start: Body,
    /// 카메라를 가야 할 자리에 바로 둔다. start 의 끝에도 들어 있다
    pub settle: Body,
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
    /// 바로 아래의 식들
    pub fn each<'a>(&'a self, f: &mut dyn FnMut(&'a E)) {
        match &self.k {
            K::Arr(_, a) | K::Not(a) | K::Neg(a) | K::Abs(a) | K::Old(a) => f(a),
            K::Agg(a) => f(&a.body),
            K::Map(_, a, b) | K::Bin(_, a, b) | K::Min(a, b) | K::Max(a, b) | K::Rand(a, b) => {
                f(a);
                f(b);
            }
            K::If(a, b, c) => {
                f(a);
                f(b);
                f(c);
            }
            K::Call(_, v) => v.iter().for_each(f),
            _ => {}
        }
    }
    /// 이 식이 읽는 것들을 모두 방문한다.
    pub fn walk<'a>(&'a self, f: &mut dyn FnMut(&'a E)) {
        f(self);
        self.each(&mut |x| x.walk(f));
    }
}

/// 안쪽까지 모든 문장
pub fn stmts<'a>(b: &'a [St], f: &mut dyn FnMut(&'a St)) {
    for s in b {
        f(s);
        match &s.k {
            S::If(_, a, b) => {
                stmts(a, f);
                stmts(b, f);
            }
            S::Match(_, v) => v.iter().for_each(|x| stmts(&x.1, f)),
            S::ForPool { body, .. } | S::ForRange { body, .. } | S::Spawn(_, _, body) | S::Scope(_, _, body) => stmts(body, f),
            _ => {}
        }
    }
}

/// 문장들 속의 모든 식 (keep과 그리기까지)
pub fn exprs<'a>(b: &'a [St], f: &mut dyn FnMut(&'a E)) {
    for s in b {
        match &s.k {
            S::Let(_, _, e) | S::SetLocal(_, e) | S::SetState(_, e) | S::SetField(_, _, e) | S::Fill(_, e) | S::Assert(e) | S::Assume(e, _) => f(e),
            S::SetArr(_, a, b) => {
                f(a);
                f(b);
            }
            S::If(c, a, b) => {
                f(c);
                exprs(a, f);
                exprs(b, f);
            }
            S::Match(e, arms) => {
                f(e);
                arms.iter().for_each(|a| exprs(&a.1, f));
            }
            S::ForPool { keep, body, .. } => {
                keep.iter().for_each(&mut *f);
                exprs(body, f);
            }
            S::ForRange { lo, hi, keep, body, .. } => {
                f(lo);
                f(hi);
                keep.iter().for_each(&mut *f);
                exprs(body, f);
            }
            S::Spawn(_, es, body) | S::Scope(_, es, body) => {
                es.iter().for_each(&mut *f);
                exprs(body, f);
            }
            S::Do(_, es) => es.iter().for_each(&mut *f),
            S::Draw(_, es, parts) => {
                es.iter().for_each(&mut *f);
                parts.iter().for_each(|p| {
                    if let Part::Num(e) = p {
                        f(e)
                    }
                });
            }
            S::Kill(_) | S::Clear(_) | S::Play(_) | S::Music(_) => {}
        }
    }
}

/// 식이 읽는 전역 값들 (fn 안까지)
#[derive(Clone, Debug, Default)]
pub struct Reads {
    pub states: BTreeSet<usize>,
    pub cnts: BTreeSet<usize>,
    /// 바뀌는 배열
    pub arrays: BTreeSet<usize>,
}

impl Program {
    pub fn reads(&self, e: &E) -> Reads {
        let mut r = Reads::default();
        self.reads_in(e, &mut r);
        r
    }
    fn reads_in(&self, e: &E, r: &mut Reads) {
        e.walk(&mut |x| match &x.k {
            K::State(i) => drop(r.states.insert(*i)),
            K::Count(i) => drop(r.cnts.insert(*i)),
            K::Arr(a, _) if !self.arrays[*a].konst => drop(r.arrays.insert(*a)),
            K::Agg(a) => {
                if let Over::Pool(q) = a.over {
                    r.cnts.insert(q);
                }
            }
            K::Call(f, _) => self.reads_in(&self.fns[*f].body, r),
            _ => {}
        });
    }

    /// 증명기가 변화를 정확히 따라갈 수 있는 집계인가. 아니면 그 까닭.
    ///
    /// 본문의 값은 한 자리(첨자 하나, 원소 하나)와 전역 값으로만 정해져야 한다. 그래야 한 자리가
    /// 바뀔 때 합이 얼마나 바뀌는지를 그 자리만 보고 안다.
    pub fn trackable(&self, a: &Agg) -> Result<(), &'static str> {
        let ranged = matches!(a.over, Over::Range(..));
        self.pointwise(&a.body, &|i| i == a.slot, ranged)
    }
    fn pointwise(&self, e: &E, here: &dyn Fn(usize) -> bool, ranged: bool) -> Result<(), &'static str> {
        let go = |x: &E| self.pointwise(x, here, ranged);
        match &e.k {
            K::Local(i) | K::Field(i, _) | K::Alive(i) | K::Id(i) if !here(*i) => Err("바깥의 지역 이름을 읽음"),
            K::Arr(a, i) if !self.arrays[*a].konst => match i.k {
                K::Local(j) if here(j) && ranged => Ok(()),
                _ if ranged => Err("array 를 도는 첨자 그대로가 아닌 곳에서 읽음"),
                _ => Err("풀을 돌면서 array 를 읽음"),
            },
            K::Agg(_) => Err("집계 안에 집계가 있음"),
            K::Old(_) => Err("집계 안에 old 가 있음. old(count(...)) 처럼 밖에 쓴다"),
            K::Held(_) | K::Pressed(_) | K::Playing(_) | K::MouseX | K::MouseY | K::Rand(..) => Err("입력이나 난수를 읽음"),
            K::Call(f, args) => {
                args.iter().try_for_each(go)?;
                // 첨자를 그대로 넘긴 매개변수는 fn 안에서도 첨자다
                let same: Vec<bool> = args.iter().map(|x| matches!(x.k, K::Local(i) if here(i))).collect();
                self.inside(&self.fns[*f].body, &same, ranged)
            }
            K::Arr(_, a) | K::Not(a) | K::Neg(a) | K::Abs(a) => go(a),
            K::Map(_, a, b) | K::Bin(_, a, b) | K::Min(a, b) | K::Max(a, b) => go(a).and_then(|_| go(b)),
            K::If(a, b, c) => go(a).and_then(|_| go(b)).and_then(|_| go(c)),
            K::Lit(_) | K::State(_) | K::Count(_) | K::Local(_) | K::Field(..) | K::Alive(_) | K::Id(_) => Ok(()),
        }
    }
    /// fn 본문: 매개변수는 모두 읽어도 되지만 array는 첨자를 그대로 받은 것으로만 읽는다
    fn inside(&self, e: &E, same: &[bool], ranged: bool) -> Result<(), &'static str> {
        let go = |x: &E| self.inside(x, same, ranged);
        match &e.k {
            K::Arr(a, i) if !self.arrays[*a].konst => match i.k {
                K::Local(j) if ranged && same.get(j) == Some(&true) => Ok(()),
                _ => Err("부르는 fn 이 array 를 도는 첨자 그대로가 아닌 곳에서 읽음"),
            },
            K::Agg(_) => Err("집계 안에 집계가 있음"),
            K::Call(f, args) => {
                args.iter().try_for_each(go)?;
                let inner: Vec<bool> = args.iter().map(|x| matches!(x.k, K::Local(i) if same.get(i) == Some(&true))).collect();
                self.inside(&self.fns[*f].body, &inner, ranged)
            }
            K::Old(_) | K::Held(_) | K::Pressed(_) | K::Playing(_) | K::MouseX | K::MouseY | K::Rand(..) => Err("입력이나 난수를 읽음"),
            K::Arr(_, a) | K::Not(a) | K::Neg(a) | K::Abs(a) => go(a),
            K::Map(_, a, b) | K::Bin(_, a, b) | K::Min(a, b) | K::Max(a, b) => go(a).and_then(|_| go(b)),
            K::If(a, b, c) => go(a).and_then(|_| go(b)).and_then(|_| go(c)),
            K::Lit(_) | K::State(_) | K::Count(_) | K::Local(_) | K::Field(..) | K::Alive(_) | K::Id(_) => Ok(()),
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
        K::Agg(a) => {
            let mut inner = loc.to_vec();
            if let Over::Range(lo, hi) = a.over {
                inner[a.slot] = (lo as i128, hi as i128);
            }
            let (lo, hi) = match a.how {
                How::Any | How::All => return (0, 1),
                How::Count => (0, 1),
                How::Sum => bounds(p, &a.body, &inner, names),
            };
            match a.over {
                Over::Range(x, y) => ((y - x + 1) as i128 * lo, (y - x + 1) as i128 * hi),
                Over::Pool(q) => (p.pools[q].cap as i128 * lo.min(0), p.pools[q].cap as i128 * hi.max(0)),
            }
        }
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
