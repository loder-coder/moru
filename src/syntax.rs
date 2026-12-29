//! 구문: 글자 → 토큰 → AST. 줄바꿈과 들여쓰기는 의미가 없다.

use crate::diag::{Diag, Loc};
use crate::ir::{Blend, Scope, Uses};

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Id(String),
    Int(i64),
    Str(String),
    Char(char),
    Color(String),
    P(&'static str),
    Eof,
}

const PUNCT: &[&str] = &["->", "=>", "==", "!=", "<=", ">=", "+=", "-=", "{", "}", "(", ")", "[", "]", "<", ">", "=", "+", "-", "*", "/", "%", ",", ":", "."];

pub fn lex(file: u16, src: &str) -> Result<Vec<(Tok, Loc)>, Diag> {
    let cs: Vec<char> = src.chars().collect();
    let (mut i, mut line, mut col) = (0, 1u32, 1u32);
    let mut out = vec![];
    'outer: while i < cs.len() {
        let c = cs[i];
        let loc = Loc { file, line, col };
        if c == '\n' {
            i += 1;
            line += 1;
            col = 1;
            continue;
        }
        if c.is_whitespace() || c == '\u{feff}' {
            i += 1;
            col += 1;
            continue;
        }
        if c == '/' && cs.get(i + 1) == Some(&'/') {
            while i < cs.len() && cs[i] != '\n' {
                i += 1;
            }
            continue;
        }
        let start = i;
        let tok = if c.is_ascii_digit() {
            while i < cs.len() && (cs[i].is_ascii_alphanumeric() || cs[i] == '_') {
                i += 1;
            }
            let s: String = cs[start..i].iter().filter(|c| **c != '_').collect();
            match s.parse::<i64>() {
                Ok(n) if n <= 1 << 40 => Tok::Int(n),
                _ => return Err(Diag::new("E001", loc, format!("숫자 `{s}` 를 읽을 수 없음")).hint("수는 10진 정수뿐이다. 소수가 필요하면 단위를 잘게 쪼갠다 (예: 1/16 픽셀 단위).")),
            }
        } else if c.is_alphabetic() || c == '_' {
            while i < cs.len() && (cs[i].is_alphanumeric() || cs[i] == '_') {
                i += 1;
            }
            Tok::Id(cs[start..i].iter().collect())
        } else if c == '#' {
            i += 1;
            while i < cs.len() && cs[i].is_ascii_alphanumeric() {
                i += 1;
            }
            Tok::Color(cs[start + 1..i].iter().collect())
        } else if c == '"' {
            i += 1;
            let mut s = String::new();
            loop {
                match cs.get(i) {
                    None | Some('\n') => return Err(Diag::new("E001", loc, "문자열이 닫히지 않음")),
                    Some('"') => break,
                    Some('\\') => {
                        i += 1;
                        s.push(match cs.get(i) {
                            Some('n') => '\n',
                            Some(c @ ('"' | '\\')) => *c,
                            _ => return Err(Diag::new("E001", loc, "알 수 없는 이스케이프 (\\n \\\" \\\\ 만 가능)")),
                        });
                    }
                    Some(c) => s.push(*c),
                }
                i += 1;
            }
            i += 1;
            Tok::Str(s)
        } else if c == '\'' {
            if i + 2 < cs.len() && cs[i + 2] == '\'' {
                i += 3;
                Tok::Char(cs[start + 1])
            } else {
                return Err(Diag::new("E001", loc, "글자는 '#' 처럼 한 글자"));
            }
        } else {
            for p in PUNCT {
                let n = p.len();
                if i + n <= cs.len() && cs[i..i + n].iter().copied().eq(p.chars()) {
                    i += n;
                    col += n as u32;
                    out.push((Tok::P(p), loc));
                    continue 'outer;
                }
            }
            let hint = match c {
                '&' => "and 를 쓴다",
                '|' => "or 를 쓴다",
                '!' => "not 을 쓴다",
                ';' => "문장 끝에 ; 를 쓰지 않는다",
                _ => "",
            };
            return Err(Diag::new("E001", loc, format!("모르는 글자 `{c}`")).hint(hint));
        };
        col += (i - start) as u32;
        out.push((tok, loc));
    }
    out.push((Tok::Eof, Loc { file, line, col }));
    Ok(out)
}

// ───────────────────────── AST ─────────────────────────

#[derive(Clone, Debug)]
pub struct Ex {
    pub k: X,
    pub loc: Loc,
}

#[derive(Clone, Debug)]
pub enum X {
    Int(i64),
    Bool(bool),
    Color(String),
    Name(String),
    Field(String, String),
    /// 풀 원소의 애니메이션에서 읽는 것: `f.look.frame`
    Sub(String, String, String),
    Index(String, Vec<Ex>),
    Call(String, Vec<Ex>),
    Bin(&'static str, Box<Ex>, Box<Ex>),
    Not(Box<Ex>),
    Neg(Box<Ex>),
    If(Box<Ex>, Box<Ex>, Box<Ex>),
    Rand(Box<Ex>, Box<Ex>),
    /// any, all, count, sum: 도는 이름, 풀 이름 또는 범위, 본문, 원문
    Agg(crate::ir::How, String, Box<Around>, Box<Ex>, String),
    Old(Box<Ex>),
}

#[derive(Clone, Debug)]
pub enum Around {
    Pool(String),
    Range(Ex, Ex),
}

#[derive(Clone, Debug)]
pub enum TyX {
    Int(Ex, Ex),
    Name(String, Loc),
}

#[derive(Clone, Debug)]
pub struct Stm {
    pub k: SX,
    pub loc: Loc,
}

#[derive(Clone, Debug)]
pub enum SX {
    Let(String, Ex),
    Var(String, TyX, Ex),
    /// 대상, 연산("=" "+=" "-="), 값
    Set(Ex, &'static str, Ex),
    Fill(String, Ex),
    If(Ex, Vec<Stm>, Vec<Stm>),
    Match(Ex, Vec<(Vec<Ex>, Vec<Stm>)>),
    ForPool(String, String, Vec<Ex>, Vec<Stm>),
    ForRange(String, Ex, Ex, Vec<Ex>, Vec<Stm>),
    Spawn(String, Vec<(String, Ex)>, Vec<Stm>),
    Kill(String),
    Clear(String),
    Assert(Ex),
    Assume(Ex, String),
    Do(String, Vec<Ex>),
    /// 이름과, 효과음이 들리는 자리
    Play(String, Option<Ex>),
    /// stop music
    Hush,
    Draw(String, Vec<Arg>),
    /// sorted, depth, layer: 뜻, 값, 안의 문장들
    Scope(Scope, Vec<Ex>, Vec<Stm>),
    /// in 카메라 by 배율 { }: 축마다 (분자, 분모)
    In(String, Vec<(Ex, Ex)>, Vec<Stm>),
    /// 애니메이션을 가진 것에 하는 일
    Effect(Ex, EffectX),
}

#[derive(Clone, Debug)]
pub enum EffectX {
    /// 처음부터 다시
    Restart,
    /// 색, 틱
    Flash(Ex, Ex),
    /// 틱
    Blink(Ex),
}

#[derive(Clone, Debug)]
pub enum Arg {
    E(Ex),
    S(String, Loc),
}

#[derive(Clone, Debug)]
pub struct Param {
    pub name: String,
    pub ty: TyX,
    pub loc: Loc,
}

#[derive(Clone, Debug)]
pub enum Step {
    Seed(i64),
    Press(Vec<Ex>),
    Hold(Vec<Ex>, Ex),
    Mouse(Ex, Ex),
    Wait(Ex),
    /// 게임을 껐다 켠다. save 만 남는다
    Restart,
    Expect(Ex),
}

/// music 의 한 항목: 수 또는 악보 한 줄
#[derive(Clone, Debug)]
pub enum Note {
    Num(Ex),
    Line(String, Loc),
}

#[derive(Clone, Debug)]
pub enum RuleX {
    Always(Ex),
    Step(Ex),
    Each(String, String, Ex),
}

pub type Names = Vec<(String, Loc)>;

#[derive(Clone, Debug)]
pub struct AnimX {
    pub name: String,
    /// 이 조건이 참인 틱에만 장이 넘어간다
    pub when: Option<Ex>,
    pub clips: Vec<ClipX>,
    pub text: String,
}
#[derive(Clone, Debug)]
pub struct ClipX {
    pub name: String,
    pub loc: Loc,
    pub from: FromX,
    /// 장마다 머무는 틱. 비었으면 8, 하나면 모든 장이 같다
    pub every: Vec<Ex>,
    pub once: bool,
}
#[derive(Clone, Debug)]
pub enum FromX {
    Sprites(Names),
    /// 앞에서 적은 클립을 좌우로 뒤집은 것
    Flip(String, Loc),
    /// art/ 의 파일, 첫 장의 자리, 오른쪽으로 이어진 장의 수
    Strip(String, Vec<Ex>, Ex),
}

#[derive(Clone, Debug)]
pub struct TilesX {
    pub name: String,
    pub grid: (String, Loc),
    /// 배열이면 한 줄의 칸 수
    pub wide: Option<Ex>,
    /// 오른쪽으로 한 칸, 아래로 한 칸 갔을 때의 거리
    pub right: Vec<Ex>,
    pub down: Vec<Ex>,
    /// 칸의 글자나 값들, 그림들, 막힌 칸인가
    pub kinds: Vec<KindX>,
    pub text: String,
}
#[derive(Clone, Debug)]
pub struct KindX {
    pub loc: Loc,
    pub keys: Vec<Ex>,
    pub pics: Vec<(PicX, Loc)>,
    pub pick: PickX,
    pub solid: bool,
}
#[derive(Clone, Debug)]
pub enum PickX {
    Around,
    Seed(Ex),
    /// 더 이어지는 칸들, 맵의 끝에서 끊기는가
    Join(Vec<Ex>, bool),
}
#[derive(Clone, Debug)]
pub enum PicX {
    Name(String),
    /// 애니메이션의 클립
    Clip(String, String),
    Color(String),
}

impl std::fmt::Display for PicX {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            PicX::Name(n) => write!(f, "{n}"),
            PicX::Clip(a, c) => write!(f, "{a}.{c}"),
            PicX::Color(c) => write!(f, "#{c}"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct CameraX {
    pub name: String,
    /// 항목마다 값 한 묶음
    pub fields: Vec<(String, Loc, Vec<Ex>)>,
    pub text: String,
}

#[derive(Clone, Debug)]
pub enum Item {
    Game {
        title: String,
        w: i64,
        h: i64,
        scale: i64,
        fps: i64,
    },
    Const(String, Ex),
    Enum(String, Names),
    /// 참이면 save: 게임을 꺼도 남는다
    State(Vec<(Param, Ex)>, bool),
    Pool(String, Ex, Vec<Param>),
    /// 이름, 길이, 원소 타입, 초깃값, 상수인가
    Array(String, Ex, TyX, Vec<Ex>, bool),
    Map(String, Names),
    Palette(Vec<(char, String, Loc)>),
    Sprite(String, Names),
    /// 이름, art/ 의 파일, 잘라 낼 자리 (x, y, w, h)
    Picture(String, String, Vec<Ex>),
    /// 바탕의 값들과, 겹치는 층마다의 값들
    Sound(String, Vec<(String, Ex)>, Vec<(Loc, Vec<(String, Ex)>)>),
    Music(String, Vec<(String, Note)>),
    Camera(CameraX),
    /// 전체, 음악, 효과음의 음량: 이름과 식
    Mixer(Vec<(String, Loc, Ex)>),
    Tiles(TilesX),
    Anim(AnimX),
    Fn {
        name: String,
        params: Vec<Param>,
        ret: TyX,
        requires: Vec<Ex>,
        ensures: Vec<Ex>,
        body: Ex,
        text: String,
    },
    Action {
        name: String,
        params: Vec<Param>,
        requires: Vec<Ex>,
        body: Vec<Stm>,
    },
    System {
        name: String,
        when: Option<Ex>,
        writes: Names,
        body: Vec<Stm>,
    },
    Start(Vec<Stm>),
    Draw(Vec<Stm>),
    Tick(Names),
    // spec/
    Intent {
        id: String,
        text: String,
        manual: bool,
    },
    Rule {
        name: String,
        intents: Names,
        rule: RuleX,
        text: String,
    },
    Goal {
        name: String,
        intents: Names,
        reach: Ex,
        within: Ex,
        toward: Option<Ex>,
        text: String,
    },
    Scenario {
        name: String,
        intents: Names,
        steps: Vec<(Step, Loc)>,
        text: String,
    },
}

pub struct Parser {
    t: Vec<(Tok, Loc)>,
    i: usize,
    /// src 가 애니메이션에 쓰는 것들
    pub uses: Uses,
    /// 선언마다의 토큰: 첫 낱말, 이름, 처음, 끝 (결과물 대장이 쓴다)
    spans: Vec<(&'static str, String, usize, usize)>,
}

/// 선언 하나. 결과물 대장이 해시와 의존을 셈하는 데 쓴다 (registry.rs)
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    /// map, system, const ... state 와 save 는 값마다, palette 는 전체와 글자마다(color) 하나씩 나온다
    pub word: &'static str,
    pub name: String,
    /// 정규 문장. 주석과 띄어쓰기가 사라진다
    pub text: String,
    /// 쓰는 이름들. 점 뒤의 이름과 `x:` 꼴의 칸 이름은 뺀다. 그림 파일은 `"hero.png"`, 스프라이트의 글자는 `color A`
    pub refs: std::collections::BTreeSet<String>,
    pub from: Loc,
    pub to: u32,
}

type P<T> = Result<T, Diag>;

const RESERVED: &[&str] = &[
    "game", "const", "enum", "state", "save", "pool", "array", "data", "map", "palette", "sprite", "sound", "music", "fn", "action", "system", "start", "draw", "tick", "intent", "rule", "goal",
    "scenario", "let", "var", "if", "then", "else", "match", "for", "in", "to", "keep", "spawn", "kill", "clear", "fill", "assert", "assume", "do", "play", "and", "or", "not", "implies", "true",
    "false", "rand", "any", "old", "when", "writes", "int", "bool",
];

const LATER: [&str; 4] = ["anim", "camera", "tiles", "mixer"];
const CMP: [&str; 6] = ["==", "!=", "<=", ">=", "<", ">"];
const DRAW: [&str; 9] = ["tiles", "background", "rect", "circle", "line", "image", "text", "centered", "frame"];

impl Parser {
    pub fn new(t: Vec<(Tok, Loc)>) -> Parser {
        Parser { t, i: 0, uses: Uses::default(), spans: vec![] }
    }
    fn peek(&self) -> &Tok {
        &self.t[self.i].0
    }
    fn loc(&self) -> Loc {
        self.t[self.i].1
    }
    fn next(&mut self) -> Tok {
        let t = self.t[self.i].0.clone();
        if self.i + 1 < self.t.len() {
            self.i += 1;
        }
        t
    }
    /// n칸 뒤의 것. 끝을 넘으면 끝이다
    fn ahead(&self, n: usize) -> &Tok {
        &self.t[(self.i + n).min(self.t.len() - 1)].0
    }
    fn is(&self, p: &str) -> bool {
        matches!(self.peek(), Tok::P(q) if *q == p)
    }
    fn kw(&self, k: &str) -> bool {
        matches!(self.peek(), Tok::Id(q) if q == k)
    }
    fn eat(&mut self, p: &str) -> bool {
        let y = self.is(p) || self.kw(p);
        if y {
            self.next();
        }
        y
    }
    fn shown(&self) -> String {
        match self.peek() {
            Tok::Id(s) => s.clone(),
            Tok::Int(n) => n.to_string(),
            Tok::Str(s) => format!("\"{s}\""),
            Tok::Char(c) => format!("'{c}'"),
            Tok::Color(c) => format!("#{c}"),
            Tok::P(p) => p.to_string(),
            Tok::Eof => "파일 끝".into(),
        }
    }
    fn fail<T>(&self, want: &str) -> P<T> {
        Err(Diag::new("E002", self.loc(), format!("{want} 이(가) 와야 하는데 `{}` 이(가) 있음", self.shown())))
    }
    fn want(&mut self, p: &str) -> P<()> {
        if self.eat(p) {
            Ok(())
        } else {
            self.fail(&format!("`{p}`"))
        }
    }
    fn name(&mut self) -> P<String> {
        match self.peek().clone() {
            Tok::Id(s) if RESERVED.contains(&s.as_str()) => Err(Diag::new("E002", self.loc(), format!("`{s}` 은(는) 예약어라서 이름으로 쓸 수 없음"))),
            Tok::Id(s) => {
                self.next();
                Ok(s)
            }
            _ => self.fail("이름"),
        }
    }
    fn int(&mut self) -> P<i64> {
        let neg = self.eat("-");
        match self.peek().clone() {
            Tok::Int(n) => {
                self.next();
                Ok(if neg { -n } else { n })
            }
            _ => self.fail("정수"),
        }
    }
    fn string(&mut self) -> P<String> {
        match self.peek().clone() {
            Tok::Str(s) => {
                self.next();
                Ok(s)
            }
            _ => self.fail("문자열"),
        }
    }
    fn rows(&mut self) -> P<Names> {
        self.want("{")?;
        let mut v = vec![];
        while !self.eat("}") {
            let l = self.loc();
            v.push((self.string()?, l));
            self.eat(",");
        }
        Ok(v)
    }

    // ── 식 ──
    pub fn expr(&mut self) -> P<Ex> {
        let loc = self.loc();
        if self.eat("if") {
            let c = self.expr()?;
            self.want("then")?;
            let a = self.expr()?;
            self.want("else")?;
            let b = self.expr()?;
            return Ok(Ex { k: X::If(c.into(), a.into(), b.into()), loc });
        }
        let a = self.or()?;
        if self.eat("implies") {
            let b = self.expr()?;
            return Ok(Ex { k: X::Bin("implies", a.into(), b.into()), loc });
        }
        Ok(a)
    }
    fn or(&mut self) -> P<Ex> {
        let mut a = self.and()?;
        while self.kw("or") {
            let loc = self.loc();
            self.next();
            a = Ex { k: X::Bin("or", a.into(), self.and()?.into()), loc };
        }
        Ok(a)
    }
    fn and(&mut self) -> P<Ex> {
        let mut a = self.not()?;
        while self.kw("and") {
            let loc = self.loc();
            self.next();
            a = Ex { k: X::Bin("and", a.into(), self.not()?.into()), loc };
        }
        Ok(a)
    }
    fn not(&mut self) -> P<Ex> {
        let loc = self.loc();
        if self.eat("not") {
            return Ok(Ex { k: X::Not(self.not()?.into()), loc });
        }
        let a = self.sum()?;
        for op in CMP {
            if self.is(op) {
                let loc = self.loc();
                self.next();
                let b = self.sum()?;
                if CMP.iter().any(|op| self.is(op)) {
                    return Err(Diag::new("E002", self.loc(), "비교는 이어 쓸 수 없음").hint("a <= b and b <= c 로 쓴다"));
                }
                return Ok(Ex { k: X::Bin(op, a.into(), b.into()), loc });
            }
        }
        Ok(a)
    }
    fn sum(&mut self) -> P<Ex> {
        let mut a = self.product()?;
        loop {
            let loc = self.loc();
            let op = match self.peek() {
                Tok::P(p @ ("+" | "-")) => *p,
                _ => return Ok(a),
            };
            self.next();
            a = Ex { k: X::Bin(op, a.into(), self.product()?.into()), loc };
        }
    }
    fn product(&mut self) -> P<Ex> {
        let mut a = self.unary()?;
        loop {
            let loc = self.loc();
            let op = match self.peek() {
                Tok::P(p @ ("*" | "/" | "%")) => *p,
                _ => return Ok(a),
            };
            self.next();
            a = Ex { k: X::Bin(op, a.into(), self.unary()?.into()), loc };
        }
    }
    fn unary(&mut self) -> P<Ex> {
        let loc = self.loc();
        if self.eat("-") {
            let e = self.unary()?;
            return Ok(Ex { k: if let X::Int(n) = e.k { X::Int(-n) } else { X::Neg(e.into()) }, loc });
        }
        self.atom()
    }
    /// `count(이름 in` 꼴인가. `count(풀)` 과 가린다.
    fn gathers(&self) -> bool {
        let at = |n: usize| self.t.get(self.i + n).map(|t| &t.0);
        at(1) == Some(&Tok::P("(")) && matches!(at(2), Some(Tok::Id(_))) && matches!(at(3), Some(Tok::Id(w)) if w == "in")
    }
    fn args(&mut self, close: &str) -> P<Vec<Ex>> {
        let mut v = vec![];
        while !self.eat(close) {
            v.push(self.expr()?);
            if !self.is(close) {
                self.want(",")?;
            }
        }
        Ok(v)
    }
    fn atom(&mut self) -> P<Ex> {
        let loc = self.loc();
        let k = match self.peek().clone() {
            Tok::Int(n) => {
                self.next();
                X::Int(n)
            }
            Tok::P("-") => return self.unary(),
            Tok::Char(c) => {
                self.next();
                X::Int(c as i64)
            }
            Tok::Color(c) => {
                self.next();
                X::Color(c)
            }
            Tok::P("(") => {
                self.next();
                let e = self.expr()?;
                self.want(")")?;
                return Ok(e);
            }
            Tok::Id(s) => match s.as_str() {
                "true" | "false" => {
                    self.next();
                    X::Bool(s == "true")
                }
                "rand" => {
                    self.next();
                    self.want("(")?;
                    let a = self.expr()?;
                    self.want("to")?;
                    let b = self.expr()?;
                    self.want(")")?;
                    X::Rand(a.into(), b.into())
                }
                "old" => {
                    self.next();
                    self.want("(")?;
                    let a = self.expr()?;
                    self.want(")")?;
                    X::Old(a.into())
                }
                "any" | "all" | "count" | "sum" if s == "any" || self.gathers() => {
                    let from = self.i;
                    self.next();
                    self.want("(")?;
                    let v = self.name()?;
                    self.want("in")?;
                    let a = self.expr()?;
                    let over = if self.eat("to") {
                        Around::Range(a, self.expr()?)
                    } else if let X::Name(p) = a.k {
                        Around::Pool(p)
                    } else {
                        return Err(Diag::new("E002", a.loc, format!("`{s}(x in 풀이름: ...)` 또는 `{s}(i in 0 to 9: ...)` 만 가능"))
                            .hint("배열은 첨자로 돈다: count(i in 0 to len(board) - 1: board[i] == 0)"));
                    };
                    self.want(":")?;
                    let e = self.expr()?;
                    self.want(")")?;
                    let how = match s.as_str() {
                        "any" => crate::ir::How::Any,
                        "all" => crate::ir::How::All,
                        "count" => crate::ir::How::Count,
                        _ => crate::ir::How::Sum,
                    };
                    X::Agg(how, v, over.into(), e.into(), self.canon(from))
                }
                _ => {
                    let n = self.name()?;
                    if self.eat("(") {
                        X::Call(n, self.args(")")?)
                    } else if self.eat("[") {
                        X::Index(n, self.args("]")?)
                    } else if self.eat(".") {
                        match self.next() {
                            Tok::Id(f) if matches!(*self.ahead(1), Tok::Id(_)) && self.eat(".") => X::Sub(n, f, self.name()?),
                            Tok::Id(f) => X::Field(n, f),
                            _ => return self.fail("필드 이름"),
                        }
                    } else {
                        X::Name(n)
                    }
                }
            },
            _ => return self.fail("식"),
        };
        Ok(Ex { k, loc })
    }

    fn ty(&mut self) -> P<TyX> {
        let loc = self.loc();
        if self.eat("int") {
            if !self.is("[") {
                return Err(Diag::new("E003", loc, "int 에는 범위가 필요함").hint("int[0 to 100] 처럼 최솟값과 최댓값(둘 다 포함)을 쓴다"));
            }
            self.want("[")?;
            let a = self.expr()?;
            self.want("to")?;
            let b = self.expr()?;
            self.want("]")?;
            return Ok(TyX::Int(a, b));
        }
        if self.eat("bool") {
            return Ok(TyX::Name("bool".into(), loc));
        }
        Ok(TyX::Name(self.name()?, loc))
    }
    fn param(&mut self) -> P<Param> {
        let loc = self.loc();
        let name = self.name()?;
        self.want(":")?;
        Ok(Param { name, ty: self.ty()?, loc })
    }
    fn params(&mut self) -> P<Vec<Param>> {
        self.want("(")?;
        let mut v = vec![];
        while !self.eat(")") {
            v.push(self.param()?);
            if !self.is(")") {
                self.want(",")?;
            }
        }
        Ok(v)
    }

    // ── 문장 ──
    fn block(&mut self) -> P<Vec<Stm>> {
        self.want("{")?;
        let mut v = vec![];
        while !self.eat("}") {
            v.push(self.stmt()?);
        }
        Ok(v)
    }
    fn if_rest(&mut self) -> P<SX> {
        let c = self.expr()?;
        let a = self.block()?;
        let mut b = vec![];
        if self.eat("else") {
            let loc = self.loc();
            if self.eat("if") {
                b.push(Stm { k: self.if_rest()?, loc });
            } else {
                b = self.block()?;
            }
        }
        Ok(SX::If(c, a, b))
    }
    fn keeps(&mut self) -> P<Vec<Ex>> {
        let mut v = vec![];
        while self.eat("keep") {
            v.push(self.expr()?);
        }
        Ok(v)
    }
    fn stmt(&mut self) -> P<Stm> {
        let loc = self.loc();
        let Tok::Id(word) = self.peek().clone() else { return self.fail("문장") };
        let k = match word.as_str() {
            "let" => {
                self.next();
                let n = self.name()?;
                self.want("=")?;
                SX::Let(n, self.expr()?)
            }
            "var" => {
                self.next();
                if matches!(self.ahead(1), Tok::P("=")) {
                    let n = self.name()?;
                    return Err(Diag::new("E002", loc, format!("var `{n}` 에 타입이 없음"))
                        .hint(format!("바뀌는 값은 범위가 계약이다: `var {n}: int[0 to 9] = ..`, `var {n}: bool = false`. 바뀌지 않으면 `let {n} = ..`")));
                }
                let p = self.param()?;
                self.want("=")?;
                SX::Var(p.name, p.ty, self.expr()?)
            }
            "if" => {
                self.next();
                self.if_rest()?
            }
            "match" => {
                self.next();
                let e = self.expr()?;
                self.want("{")?;
                let mut arms = vec![];
                while !self.eat("}") {
                    let mut pats = vec![self.atom()?];
                    while self.eat(",") {
                        pats.push(self.atom()?);
                    }
                    self.want("=>")?;
                    arms.push((pats, self.block()?));
                }
                SX::Match(e, arms)
            }
            "for" => {
                self.next();
                let v = self.name()?;
                self.want("in")?;
                let a = self.expr()?;
                if self.eat("to") {
                    let b = self.expr()?;
                    let k = self.keeps()?;
                    SX::ForRange(v, a, b, k, self.block()?)
                } else if let X::Name(p) = a.k {
                    let k = self.keeps()?;
                    SX::ForPool(v, p, k, self.block()?)
                } else {
                    return Err(Diag::new("E002", a.loc, "`for x in 풀이름` 또는 `for i in 0 to 9` 만 가능").hint("`to` 는 끝 값을 포함한다"));
                }
            }
            "spawn" => {
                self.next();
                let p = self.name()?;
                self.want("{")?;
                let mut fs = vec![];
                while !self.eat("}") {
                    let f = self.name()?;
                    self.want(":")?;
                    fs.push((f, self.expr()?));
                    if !self.is("}") {
                        self.want(",")?;
                    }
                }
                if !self.eat("else") {
                    return Err(Diag::new("E004", loc, "spawn 에는 else 가 필요함").hint("풀이 가득 찼을 때 할 일을 쓴다. 할 일이 없으면 `else { }`."));
                }
                SX::Spawn(p, fs, self.block()?)
            }
            "kill" => {
                self.next();
                SX::Kill(self.name()?)
            }
            "clear" => {
                self.next();
                SX::Clear(self.name()?)
            }
            "fill" => {
                self.next();
                let a = self.name()?;
                self.want("=")?;
                SX::Fill(a, self.expr()?)
            }
            "assert" => {
                self.next();
                SX::Assert(self.expr()?)
            }
            "assume" => {
                self.next();
                let e = self.expr()?;
                if !matches!(self.peek(), Tok::Str(_)) {
                    return Err(Diag::new("E005", loc, "assume 에는 이유가 필요함").hint("assume 식 \"왜 참인지\" — 검수 보고서에 그대로 공개된다"));
                }
                SX::Assume(e, self.string()?)
            }
            "do" => {
                self.next();
                let n = self.name()?;
                self.want("(")?;
                SX::Do(n, self.args(")")?)
            }
            "play" => {
                self.next();
                let n = self.name()?;
                // pan 은 예약어가 아니다: 다음 줄이 `pan = 3` 이면 그 이름의 대입이다
                let at = self.kw("pan") && !matches!(self.ahead(1), Tok::P("=" | "+=" | "-=" | "[" | "."));
                if at {
                    self.next();
                }
                SX::Play(n, if at { Some(self.expr()?) } else { None })
            }
            "stop" if matches!(self.ahead(1), Tok::Id(w) if w == "music") => {
                self.next();
                self.next();
                SX::Hush
            }
            "in" => {
                self.next();
                let n = self.name()?;
                let mut by = vec![];
                if self.eat("by") {
                    if self.eat("(") {
                        by.push(self.ratio()?);
                        self.want(",")?;
                        by.push(self.ratio()?);
                        self.want(")")?;
                    } else {
                        by.push(self.ratio()?);
                    }
                }
                SX::In(n, by, self.block()?)
            }
            "sorted" if *self.ahead(1) == Tok::P("{") => {
                self.next();
                SX::Scope(Scope::Sorted, vec![], self.block()?)
            }
            "depth" | "layer" if self.fresh() => {
                self.next();
                let s = if word == "depth" { Scope::Depth } else { Scope::Layer };
                SX::Scope(s, vec![self.expr()?], self.block()?)
            }
            // 게임이 지은 이름과 섞이지 않게, 뒤에 이름이 올 때만 이 뜻이다
            // blend 뒤에 이름이 바로 올 때만. `blend = 3` 은 게임이 지은 이름이다
            "blend" if matches!(*self.ahead(1), Tok::Id(_)) => {
                self.next();
                let l = self.loc();
                let mode = match self.next() {
                    Tok::Id(m) if m == "Alpha" => Blend::Alpha,
                    Tok::Id(m) if m == "Additive" => Blend::Additive,
                    _ => return Err(Diag::new("E010", l, "그런 섞는 방식이 없음").hint("blend Alpha 50 { 비치는 그림들 }, blend Additive { 빛나는 그림들 }. 수는 세기(0~100)이고 없으면 100")),
                };
                let strength = if self.is("{") { vec![] } else { vec![self.expr()?] };
                SX::Scope(Scope::Blend(mode), strength, self.block()?)
            }
            "restart" | "blink" if matches!(*self.ahead(1), Tok::Id(_)) => {
                self.next();
                let of = self.atom()?;
                if word == "restart" {
                    SX::Effect(of, EffectX::Restart)
                } else {
                    self.want("for")?;
                    self.uses.blink = true;
                    SX::Effect(of, EffectX::Blink(self.expr()?))
                }
            }
            "flash" if self.fresh() => {
                self.next();
                let from = self.i;
                if let (Tok::Id(_), Ok(of)) = (self.peek().clone(), self.atom()) {
                    // `flash 이름 색 for 틱`. 색 자리에 다른 것이 오면 `flash 색 when 조건 { 그림들 }` 이다
                    if matches!(self.peek(), Tok::Color(_) | Tok::Int(_)) || matches!(self.peek(), Tok::Id(w) if !RESERVED.contains(&w.as_str())) {
                        let color = self.expr()?;
                        self.want("for")?;
                        self.uses.flash = true;
                        return Ok(Stm { k: SX::Effect(of, EffectX::Flash(color, self.expr()?)), loc });
                    }
                }
                self.i = from;
                let mut vals = vec![self.expr()?];
                vals.push(if self.eat("when") { self.expr()? } else { Ex { k: X::Bool(true), loc } });
                SX::Scope(Scope::Flash, vals, self.block()?)
            }
            w if DRAW.contains(&w) && matches!(*self.ahead(1), Tok::P("(")) => {
                self.next();
                self.next();
                let mut v = vec![];
                while !self.eat(")") {
                    let l = self.loc();
                    v.push(if matches!(self.peek(), Tok::Str(_)) { Arg::S(self.string()?, l) } else { Arg::E(self.expr()?) });
                    if !self.is(")") {
                        self.want(",")?;
                    }
                }
                SX::Draw(word, v)
            }
            _ => {
                let target = self.atom()?;
                self.uses.speed |= matches!(&target.k, X::Field(_, p) | X::Sub(_, _, p) if p == "speed");
                if !matches!(target.k, X::Name(_) | X::Field(..) | X::Sub(..) | X::Index(..)) {
                    return Err(Diag::new("E002", loc, "문장이 아님").hint("동작 호출은 `do 이름(인자)` 로 쓴다"));
                }
                for op in ["=", "+=", "-="] {
                    if self.is(op) {
                        self.next();
                        return Ok(Stm { k: SX::Set(target, op, self.expr()?), loc });
                    }
                }
                return self.fail("`=`, `+=`, `-=`");
            }
        };
        Ok(Stm { k, loc })
    }

    /// `1/2` 또는 `2`
    fn ratio(&mut self) -> P<(Ex, Ex)> {
        let a = self.atom()?;
        let loc = a.loc;
        Ok((a, if self.eat("/") { self.atom()? } else { Ex { k: X::Int(1), loc } }))
    }
    /// 값 하나, 또는 `(값, 값, ..)`
    fn tuple(&mut self) -> P<Vec<Ex>> {
        let from = self.i;
        if self.eat("(") {
            let a = self.expr()?;
            if self.eat(",") {
                let mut v = vec![a];
                v.extend(self.args(")")?);
                return Ok(v);
            }
            self.i = from; // `(a + b) * 2` 처럼 괄호로 시작하는 식
        }
        Ok(vec![self.expr()?])
    }

    /// 뒤에 `=` 가 오면 다음 클립의 이름이다
    fn word(&mut self, w: &str) -> bool {
        self.kw(w) && *self.ahead(1) != Tok::P("=") && self.eat(w)
    }
    fn clip(&mut self) -> P<ClipX> {
        let loc = self.loc();
        let name = self.name()?;
        self.want("=")?;
        let l = self.loc();
        let from = if self.eat("[") {
            FromX::Sprites(self.idents("]")?)
        } else if let Tok::Str(_) = self.peek() {
            let file = self.string()?;
            self.want("cut")?;
            self.want("(")?;
            let cut = self.args(")")?;
            if cut.len() != 4 {
                return Err(Diag::new("E002", l, "cut 에는 수 네 개가 필요함").hint("클립 = \"파일.png\" cut (x, y, 폭, 높이) frames 4 — 첫 장의 자리. 나머지는 오른쪽으로 이어진다"));
            }
            self.want("frames")?;
            FromX::Strip(file, cut, self.expr()?)
        } else if self.kw("flip") && matches!(*self.ahead(1), Tok::Id(_)) && *self.ahead(2) != Tok::P("=") {
            self.next();
            let l = self.loc();
            FromX::Flip(self.name()?, l)
        } else {
            FromX::Sprites(vec![(self.name()?, l)])
        };
        let mut every = vec![];
        if self.word("every") {
            every = if self.eat("[") { self.args("]")? } else { vec![self.expr()?] };
        }
        Ok(ClipX { name, loc, from, every, once: self.word("once") })
    }

    fn pic(&mut self) -> P<(PicX, Loc)> {
        let loc = self.loc();
        if let Tok::Color(c) = self.peek().clone() {
            self.next();
            return Ok((PicX::Color(c), loc));
        }
        let n = self.name()?;
        Ok((if self.eat(".") { PicX::Clip(n, self.name()?) } else { PicX::Name(n) }, loc))
    }

    /// 이 낱말이 문장의 머리말인가. 대입이면 게임이 지은 이름이다: `depth = 3`, `layer[i] += 1`
    fn fresh(&self) -> bool {
        !matches!(*self.ahead(1), Tok::P("=" | "+=" | "-=" | "[" | "."))
    }

    fn idents(&mut self, close: &str) -> P<Names> {
        let mut v = vec![];
        while !self.eat(close) {
            let l = self.loc();
            v.push((self.name()?, l));
            self.eat(",");
        }
        Ok(v)
    }
    fn list(&mut self) -> P<Names> {
        let mut v = vec![];
        loop {
            let l = self.loc();
            v.push((self.name()?, l));
            if !self.eat(",") {
                return Ok(v);
            }
        }
    }
    fn covers(&mut self) -> P<Names> {
        self.want("for")?;
        self.list()
    }
    fn keys(&mut self) -> P<Vec<Ex>> {
        let mut v = vec![self.atom()?];
        while self.eat(",") {
            v.push(self.atom()?);
        }
        Ok(v)
    }
    /// 보고서와 명세 잠금에 쓰는 정규 문장. 주석과 줄바꿈은 무시하고 띄어쓰기를 고르게 한다.
    fn canon(&self, from: usize) -> String {
        self.canon_of(from, self.i)
    }
    fn canon_of(&self, from: usize, to: usize) -> String {
        const STEPS: [&str; 7] = ["seed", "press", "hold", "wait", "mouse", "restart", "expect"];
        let mut p = Parser::new(self.t[from..to].to_vec());
        p.t.push((Tok::Eof, self.loc()));
        let story = matches!(p.peek(), Tok::Id(w) if w == "scenario");
        let (mut s, mut last) = (String::new(), Tok::Eof);
        while !matches!(p.peek(), Tok::Eof) {
            let now = p.peek().clone();
            let sign = |t: &Tok, set: &[&str]| matches!(t, Tok::P(x) if set.contains(&&x[..]));
            let named = matches!(&last, Tok::Id(w) if !RESERVED.contains(&w.as_str()) || matches!(w.as_str(), "old" | "any" | "rand"));
            if story && matches!(&now, Tok::Id(w) if STEPS.contains(&w.as_str())) {
                s += "\n  ";
            } else if story && sign(&now, &["}"]) {
                s += "\n";
            } else if !(s.is_empty() || sign(&now, &[")", "]", ",", ".", ":"]) || sign(&last, &["(", "[", "."]) || named && sign(&now, &["(", "["])) {
                s.push(' ');
            }
            s += &p.shown();
            last = now;
            p.next();
        }
        s
    }

    // ── 항목 ──
    pub fn file(&mut self, spec: bool) -> P<Vec<(Item, Loc)>> {
        let mut v = vec![];
        while !matches!(self.peek(), Tok::Eof) {
            let loc = self.loc();
            let from = self.i;
            let Tok::Id(word) = self.peek().clone() else { return self.fail("선언") };
            let is_spec = matches!(word.as_str(), "intent" | "rule" | "goal" | "scenario");
            // 뒤에 생긴 낱말은 예약어가 아니다. 이름으로 쓰던 게임이 그대로 돌아야 한다
            let known = RESERVED.contains(&word.as_str()) || LATER.contains(&word.as_str());
            if known && is_spec != spec {
                let dir = if is_spec { "spec/" } else { "src/" };
                return Err(Diag::new("E006", loc, format!("`{word}` 은(는) {dir} 폴더에 둔다")).hint("사람은 spec/ 만 읽고 src/ 는 기계가 검수한다. 둘을 섞을 수 없다."));
            }
            self.next();
            v.push((self.item(&word, loc, from)?, loc));
            if let Some(w) = RESERVED.iter().chain(&LATER).find(|w| **w == word).filter(|w| !matches!(**w, "state" | "save")) {
                let name = match &self.t[from + 1].0 {
                    Tok::Id(n) if !matches!(*w, "game" | "start" | "draw" | "tick" | "palette" | "mixer") => n.clone(),
                    _ => word,
                };
                self.spans.push((w, name, from, self.i));
            }
        }
        Ok(v)
    }

    /// file 로 읽은 것의 조각들
    pub fn pieces(&self) -> Vec<Piece> {
        let one = |(word, name, from, to): &(&'static str, String, usize, usize)| {
            let t = &self.t[*from..*to];
            let mut refs = std::collections::BTreeSet::new();
            for (i, (tok, _)) in t.iter().enumerate() {
                let is = |j: Option<usize>, p: &str| matches!(j.and_then(|j| t.get(j)), Some((Tok::P(x), _)) if *x == p);
                match tok {
                    Tok::Id(w) if !is(i.checked_sub(1), ".") && !is(Some(i + 1), ":") => drop(refs.insert(w.clone())),
                    Tok::Str(s) if matches!(*word, "sprite" | "anim") && s.ends_with(".png") => drop(refs.insert(format!("\"{s}\""))),
                    Tok::Str(s) if *word == "sprite" => refs.extend(s.chars().filter(|c| *c != '.').map(|c| format!("color {c}"))),
                    _ => {}
                }
            }
            match *word {
                // 색 하나는 팔레트의 것이다
                "color" => drop(refs.insert("palette".into())),
                "palette" => refs.clear(),
                // 화면의 크기는 이름을 부르지 않고 쓴다
                "draw" => drop(refs.insert("game".into())),
                _ => {}
            }
            refs.remove(name);
            Piece { word, name: name.clone(), text: self.canon_of(*from, *to), refs, from: t[0].1, to: t[t.len() - 1].1.line }
        };
        self.spans.iter().map(one).collect()
    }

    fn item(&mut self, word: &str, loc: Loc, from: usize) -> P<Item> {
        Ok(match word {
            "game" => {
                let title = self.string()?;
                let (mut w, mut h, mut scale, mut fps) = (320, 240, 3, 60);
                self.want("{")?;
                while !self.eat("}") {
                    if self.eat("screen") {
                        w = self.int()?;
                        h = self.int()?;
                    } else if self.eat("scale") {
                        scale = self.int()?;
                    } else if self.eat("fps") {
                        fps = self.int()?;
                    } else {
                        return self.fail("screen, scale, fps");
                    }
                }
                Item::Game { title, w, h, scale, fps }
            }
            "const" => {
                let n = self.name()?;
                self.want("=")?;
                Item::Const(n, self.expr()?)
            }
            "enum" => {
                let n = self.name()?;
                self.want("{")?;
                Item::Enum(n, self.idents("}")?)
            }
            "state" | "save" => {
                self.want("{")?;
                let mut fs = vec![];
                while !self.eat("}") {
                    let at = self.i;
                    let p = self.param()?;
                    self.want("=")?;
                    fs.push((p, self.expr()?));
                    if let Tok::Id(n) = &self.t[at].0 {
                        self.spans.push((if word == "save" { "save" } else { "state" }, n.clone(), at, self.i));
                    }
                }
                Item::State(fs, word == "save")
            }
            "pool" => {
                let n = self.name()?;
                self.want("[")?;
                let cap = self.expr()?;
                self.want("]")?;
                self.want("{")?;
                let mut fs = vec![];
                while !self.eat("}") {
                    fs.push(self.param()?);
                    self.eat(",");
                }
                Item::Pool(n, cap, fs)
            }
            "array" | "data" => {
                let n = self.name()?;
                self.want("[")?;
                let len = self.expr()?;
                self.want("]")?;
                self.want(":")?;
                let ty = self.ty()?;
                self.want("=")?;
                let init = if self.eat("[") { self.args("]")? } else { vec![self.expr()?] };
                Item::Array(n, len, ty, init, word == "data")
            }
            "map" => Item::Map(self.name()?, self.rows()?),
            "palette" => {
                self.want("{")?;
                let mut v = vec![];
                while !self.eat("}") {
                    let l = self.loc();
                    let n = self.name()?;
                    self.want(":")?;
                    let mut cs = n.chars();
                    let (Some(c), None) = (cs.next(), cs.next()) else {
                        return Err(Diag::new("E007", l, "팔레트 이름은 소문자 한 글자"));
                    };
                    match self.next() {
                        Tok::Color(s) => v.push((c, s, l)),
                        _ => return self.fail("색"),
                    }
                    self.spans.push(("color", format!("color {c}"), self.i - 3, self.i));
                    self.eat(",");
                }
                Item::Palette(v)
            }
            "sprite" => {
                let n = self.name()?;
                if !self.eat("=") {
                    return Ok(Item::Sprite(n, self.rows()?));
                }
                let file = self.string()?;
                let mut cut = vec![];
                if self.eat("cut") {
                    self.want("(")?;
                    cut = self.args(")")?;
                    if cut.len() != 4 {
                        return Err(Diag::new("E002", loc, "cut 에는 수 네 개가 필요함").hint("sprite 이름 = \"파일.png\" cut (x, y, 폭, 높이)"));
                    }
                }
                Item::Picture(n, file, cut)
            }
            "music" => {
                let n = self.name()?;
                self.want("{")?;
                let mut v = vec![];
                while !self.eat("}") {
                    let k = self.name()?;
                    self.want(":")?;
                    let l = self.loc();
                    v.push((k, if matches!(self.peek(), Tok::Str(_)) { Note::Line(self.string()?, l) } else { Note::Num(self.expr()?) }));
                    self.eat(",");
                }
                Item::Music(n, v)
            }
            "anim" => {
                let name = self.name()?;
                let when = if self.eat("when") { Some(self.expr()?) } else { None };
                self.want("{")?;
                let mut clips = vec![];
                while !self.eat("}") {
                    clips.push(self.clip()?);
                    self.eat(",");
                }
                Item::Anim(AnimX { name, when, clips, text: self.canon(from) })
            }
            "tiles" => {
                let name = self.name()?;
                self.want("=")?;
                let l = self.loc();
                let grid = (self.name()?, l);
                let wide = if self.eat("wide") { Some(self.expr()?) } else { None };
                let (right, down) = if self.eat("size") {
                    let v = self.tuple()?;
                    let zero = Ex { k: X::Int(0), loc: l };
                    (vec![v[0].clone(), zero.clone()], vec![zero, v[v.len() - 1].clone()])
                } else if self.eat("right") {
                    let r = self.tuple()?;
                    self.want("down")?;
                    (r, self.tuple()?)
                } else {
                    return self.fail("`size 16` 또는 `right (16, 8) down (-16, 8)`");
                };
                self.want("{")?;
                let mut kinds = vec![];
                while !self.eat("}") {
                    let l = self.loc();
                    let keys = self.keys()?;
                    let (mut pics, mut pick) = (vec![], PickX::Around);
                    if self.eat("=") {
                        let join = self.kw("join") && matches!(self.ahead(1), Tok::P("["));
                        if join {
                            self.next();
                        }
                        if self.eat("[") {
                            while !self.eat("]") {
                                pics.push(self.pic()?);
                                self.eat(",");
                            }
                            if join {
                                let with = if self.eat("with") { self.keys()? } else { vec![] };
                                pick = PickX::Join(with, self.eat("bounded"));
                            } else if self.kw("seed") && !matches!(self.ahead(1), Tok::P("=" | ",")) {
                                self.next();
                                pick = PickX::Seed(self.atom()?);
                            }
                        } else {
                            pics.push(self.pic()?);
                        }
                    }
                    let solid = self.eat("solid");
                    if pics.is_empty() && !solid {
                        return Err(Diag::new("E002", l, "칸에 그림도 solid 도 없음").hint("'#' = 그림. 여러 칸이 같은 그림이면 쉼표로 잇는다: '.', 'T' = grass. 그리지 않는 칸은 적지 않는다"));
                    }
                    kinds.push(KindX { loc: l, keys, pics, pick, solid });
                }
                Item::Tiles(TilesX { name, grid, wide, right, down, kinds, text: self.canon(from) })
            }
            "camera" => {
                let n = self.name()?;
                self.want("{")?;
                let mut v = vec![];
                while !self.eat("}") {
                    let l = self.loc();
                    let k = self.name()?;
                    self.want(":")?;
                    v.push((k, l, self.tuple()?));
                    self.eat(",");
                }
                Item::Camera(CameraX { name: n, fields: v, text: self.canon(from) })
            }
            "mixer" => {
                self.want("{")?;
                let mut v = vec![];
                while !self.eat("}") {
                    let l = self.loc();
                    // music 은 예약어지만 여기서는 음량의 이름이다
                    let Tok::Id(k) = self.next() else { return Err(Diag::new("E002", l, "음량의 이름이 와야 함").hint("mixer { master: 100, music: 60, sfx: 80 }")) };
                    self.want(":")?;
                    v.push((k, l, self.expr()?));
                    self.eat(",");
                }
                Item::Mixer(v)
            }
            "sound" => {
                let n = self.name()?;
                self.want("{").map_err(|d| d.hint(format!("sound {n} {{ preset: Coin }} 또는 sound {n} {{ freq: 600, slide: 200, ms: 120, volume: 40, noise: 0 }}")))?;
                let (mut v, mut layers) = (vec![], vec![]);
                while !self.eat("}") {
                    let l = self.loc();
                    let k = self.name()?;
                    if k == "layer" && self.eat("{") {
                        let mut v = vec![];
                        while !self.eat("}") {
                            let k = self.name()?;
                            self.want(":")?;
                            v.push((k, self.expr()?));
                            self.eat(",");
                        }
                        layers.push((l, v));
                    } else {
                        self.want(":")?;
                        v.push((k, self.expr()?));
                    }
                    self.eat(",");
                }
                Item::Sound(n, v, layers)
            }
            "fn" => {
                let name = self.name()?;
                let params = self.params()?;
                self.want("->")?;
                let ret = self.ty()?;
                let (mut requires, mut ensures) = (vec![], vec![]);
                loop {
                    if self.eat("requires") {
                        requires.push(self.expr()?);
                    } else if self.eat("ensures") {
                        ensures.push(self.expr()?);
                    } else {
                        break;
                    }
                }
                self.want("=")?;
                let body = self.expr()?;
                Item::Fn { name, params, ret, requires, ensures, body, text: self.canon(from) }
            }
            "action" => {
                let name = self.name()?;
                let params = self.params()?;
                let mut requires = vec![];
                while self.eat("requires") {
                    requires.push(self.expr()?);
                }
                if self.kw("ensures") {
                    return Err(
                        Diag::new("E002", self.loc(), "action 에는 ensures 가 없음").hint("action 은 부르는 자리마다 본문을 펼쳐 증명하므로 필요 없다. 보장할 것이 있으면 본문 끝에 assert 로 적는다")
                    );
                }
                Item::Action { name, params, requires, body: self.block()? }
            }
            "system" => {
                let name = self.name()?;
                let when = if self.eat("when") { Some(self.expr()?) } else { None };
                // 없으면 아무것도 바꾸지 않는다는 뜻이다. 사실과 다르면 E020이 목록을 알려 준다
                let writes = if self.eat("writes") { self.list()? } else { vec![] };
                Item::System { name, when, writes, body: self.block()? }
            }
            "start" => Item::Start(self.block()?),
            "draw" => Item::Draw(self.block()?),
            "tick" => {
                self.want("{")?;
                Item::Tick(self.idents("}")?)
            }
            "intent" => {
                let id = self.name()?;
                let text = self.string()?;
                Item::Intent { id, text, manual: self.eat("manual") }
            }
            "rule" => {
                let name = self.name()?;
                let intents = self.covers()?;
                self.want(":")?;
                let rule = if self.eat("always") {
                    RuleX::Always(self.expr()?)
                } else if self.eat("step") {
                    RuleX::Step(self.expr()?)
                } else if self.eat("each") {
                    let v = self.name()?;
                    self.want("in")?;
                    let p = self.name()?;
                    self.want(":")?;
                    RuleX::Each(v, p, self.expr()?)
                } else {
                    return self.fail("always, step, each");
                };
                Item::Rule { name, intents, rule, text: self.canon(from) }
            }
            "goal" => {
                let name = self.name()?;
                let intents = self.covers()?;
                self.want(":")?;
                self.want("reach")?;
                let reach = self.expr()?;
                self.want("within")?;
                let within = self.expr()?;
                let toward = if self.eat("toward") { Some(self.expr()?) } else { None };
                Item::Goal { name, intents, reach, within, toward, text: self.canon(from) }
            }
            "scenario" => {
                let name = self.name()?;
                let intents = self.covers()?;
                self.want("{")?;
                let mut steps = vec![];
                while !self.eat("}") {
                    let l = self.loc();
                    let s = if self.eat("seed") {
                        Step::Seed(self.int()?)
                    } else if self.eat("press") {
                        Step::Press(self.keys()?)
                    } else if self.eat("hold") {
                        let k = self.keys()?;
                        self.want("for")?;
                        Step::Hold(k, self.expr()?)
                    } else if self.eat("mouse") {
                        self.want("(")?;
                        let x = self.expr()?;
                        self.want(",")?;
                        let y = self.expr()?;
                        self.want(")")?;
                        Step::Mouse(x, y)
                    } else if self.eat("wait") {
                        Step::Wait(self.expr()?)
                    } else if self.eat("restart") {
                        Step::Restart
                    } else if self.eat("expect") {
                        Step::Expect(self.expr()?)
                    } else {
                        return self.fail("seed, press, hold, mouse, wait, restart, expect");
                    };
                    steps.push((s, l));
                }
                Item::Scenario { name, intents, steps, text: self.canon(from) }
            }
            _ => {
                self.i = from;
                return self.fail("선언(game, const, enum, state, save, pool, array, data, map, palette, sprite, sound, music, mixer, anim, camera, tiles, fn, action, system, start, draw, tick / intent, rule, goal, scenario)");
            }
        })
    }

    /// 문자열 속 `{식}` 하나를 읽는다.
    pub fn whole_expr(&mut self) -> P<Ex> {
        let e = self.expr()?;
        if !matches!(self.peek(), Tok::Eof) {
            return self.fail("`}`");
        }
        Ok(e)
    }
}
