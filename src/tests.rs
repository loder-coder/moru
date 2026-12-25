//! 검증기 시험. 핵심은 `verifier_never_contradicts_the_vm`: 무작위 프로그램에서
//! 증명된 의무가 실제 실행에서 깨지는 일이 한 번도 없어야 한다.

use crate::code::compile;
use crate::ir::Program;
use crate::sim::{self, Rng};
use crate::vc::{self, Obl};

fn load(src: &str, spec: &str) -> Result<Program, Vec<crate::diag::Diag>> {
    crate::check::load(&[("src".into(), src.into(), false), ("spec".into(), spec.into(), true)]).1
}

fn program(src: &str, spec: &str) -> Program {
    let src = format!("game \"t\" {{ screen 64 64 }}\n{src}\ndraw {{ }}");
    load(&src, spec).unwrap_or_else(|e| panic!("{}", crate::project::diags(&e)))
}

/// 증명되지 않은 의무의 코드들
fn failures(src: &str, spec: &str) -> Vec<&'static str> {
    let mut v: Vec<_> = vc::verify_all(&program(src, spec)).iter().filter(|o| !o.ok()).map(|o| o.code).collect();
    v.sort();
    v
}

fn errors(src: &str) -> Vec<&'static str> {
    let src = format!("game \"t\" {{ screen 64 64 }}\n{src}\ndraw {{ }}");
    load(&src, "").err().unwrap_or_default().iter().map(|d| d.code).collect()
}

#[test]
fn proves_clamped_and_guarded_updates() {
    let s = "state { a: int[0 to 10] = 0  b: int[0 to 10] = 5 }
      system s writes a, b { a = min(a + 3, 10)  if b > 0 { b -= 1 } else { b = 10 } } tick { s }";
    assert!(failures(s, "").is_empty());
}

#[test]
fn catches_overflowing_range() {
    assert_eq!(failures("state { a: int[0 to 10] = 0 } system s writes a { a += 1 } tick { s }", ""), ["V01"]);
}

#[test]
fn catches_double_kill_and_accepts_the_fix() {
    let s = |guard: &str| {
        format!(
            "pool e[4] {{ x: int[0 to 9] }} pool b[4] {{ x: int[0 to 9] }}
             state {{ n: int[0 to 9] = 0 }}
             system hit writes e, b, n {{ for i in e {{ for j in b {{ if {guard} i.x == j.x {{ kill i  kill j  n = min(n + 1, 9) }} }} }} }}
             tick {{ hit }}"
        )
    };
    assert_eq!(failures(&s(""), ""), ["V06"]);
    assert!(failures(&s("i.alive and"), "").is_empty());
}

#[test]
fn same_pool_pairs_need_an_identity_check() {
    let s = |guard: &str| {
        format!(
            "pool e[4] {{ x: int[0 to 9] }}
             system merge writes e {{ for a in e {{ for b in e {{ if a.alive {guard} and a.x == b.x {{ kill b  a.x = 0 }} }} }} }}
             tick {{ merge }}"
        )
    };
    assert!(failures(&s("and a.id != b.id"), "").is_empty());
    // 자기 자신을 지운 뒤 다시 만나지는 않으므로 이것도 안전하다
    assert!(failures(&s(""), "").is_empty());
}

/// 안팎의 반복이 같은 원소를 가리킬 수 있고, 반복은 바깥에서 본 값을 바꿀 수 있다.
#[test]
fn aliases_and_loop_effects_are_seen() {
    let s = |body: &str| {
        format!(
            "pool e[4] {{ x: int[0 to 9] }} pool z[4] {{ x: int[0 to 9] }} state {{ n: int[0 to 9] = 0 }}
             action bump() {{ n = min(n + 1, 9) }}
             system s writes e, z, n {{ {body} }} tick {{ s }}"
        )
    };
    let end = "for q in z { kill q } do bump()"; // writes를 맞추기 위한 꼬리
    let end2 = "for q in z { kill q } for q in e { q.x = 1 } do bump()";
    // 안쪽에서 b를 바꾸면 같은 원소인 a도 바뀐다
    assert_eq!(failures(&s(&format!("for a in e {{ for b in e {{ let v = a.x  b.x = 0  assert a.x == v }} }} {end}")), ""), ["V09"]);
    assert!(failures(&s(&format!("for a in e {{ for b in e {{ if a.id != b.id {{ let v = a.x  b.x = 0  assert a.x == v }} }} }} {end}")), "").is_empty());
    assert_eq!(failures(&s(&format!("for a in e {{ for b in e {{ if a.alive {{ kill b  kill a }} }} }} {end}")), ""), ["V06"]);
    assert!(failures(&s(&format!("for a in e {{ for b in e {{ if a.alive and a.id != b.id {{ kill b  kill a }} }} }} {end}")), "").is_empty());
    // 반복이 끝난 뒤, 그 안에서 바뀐 것은 모르는 값이다
    assert_eq!(failures(&s(&format!("for a in e {{ let v = a.x  for i in 0 to 2 {{ a.x = min(a.x + 1, 9) }} assert a.x == v }} {end}")), ""), ["V09"]);
    assert!(failures(&s(&format!("for a in e {{ let v = a.x  for i in 0 to 2 {{ a.x = min(a.x + 1, 9) }} assert a.x >= v }} {end}")), "").is_empty());
    assert_eq!(failures(&s(&format!("let v = count(z) for a in z {{ kill a }} assert count(z) == v {end2}")), ""), ["V09"]);
    assert_eq!(failures(&s(&format!("let v = n for i in 0 to 2 {{ do bump() }} assert n == v {end2}")), ""), ["V09"]);
    // 추론한 불변식은 보존까지 증명되어야 한다
    assert_eq!(failures(&s(&format!("n = 0 for i in 0 to 2 {{ n = 5 }} for i in 0 to 2 {{ if n == 5 {{ n = 1 }} else {{ n = 7 }} }} assert n <= 5 {end2}")), ""), ["V09"]);
}

#[test]
fn induction_needs_a_strong_enough_rule() {
    let s = "state { a: int[0 to 9] = 0  b: int[0 to 9] = 0 }
      system s writes a, b { if a < 9 { a += 1  b = a } } tick { s }";
    let i = "intent I \"\"";
    assert!(failures(s, &format!("{i} rule r for I: always a == b")).is_empty());
    let t = "state { a: int[0 to 9] = 0  b: int[0 to 9] = 0 }
      system s writes a, b { if a < 9 { a += 1 } b = a } tick { s }";
    assert!(failures(t, &format!("{i} rule r for I: always b <= a")).is_empty());
    let u = "state { a: int[0 to 9] = 0  b: int[0 to 9] = 0 }
      system s writes a { if a < 9 { a += 1 } } system t writes b { b = a } tick { s t }";
    assert_eq!(failures(u, &format!("{i} rule r for I: always a == b")), ["V10"]);
}

#[test]
fn step_and_each_rules() {
    let s = "pool e[4] { x: int[0 to 9] } state { top: int[0 to 9] = 9 }
      system s writes e { spawn e { x: 3 } else { } for i in e { if i.x > 0 { i.x -= 1 } } } tick { s }";
    let i = "intent I \"\"";
    assert!(failures(s, &format!("{i} rule r for I: each k in e: k.x <= 3")).is_empty());
    assert!(!failures(s, &format!("{i} rule r for I: each k in e: k.x <= 2")).is_empty());
    assert!(!failures(s, &format!("{i} rule r for I: each k in e: k.x >= 1")).is_empty());
    // 원소는 그대로인데 전역 상태가 바뀌어 깨지는 경우
    let t = "pool e[4] { x: int[0 to 9] } state { top: int[0 to 9] = 9 }
      system s writes e { let r = 5  spawn e { x: r } else { } } system t writes top { top = 0 } tick { s t }";
    assert!(failures(t, &format!("{i} rule r for I: each k in e: k.x <= top")).contains(&"V12"));
    // spawn 과 원소 변경은 규칙을 지키므로, 전역 변화를 따로 보지 않으면 놓친다
    let g = |low: &str| {
        format!(
            "pool e[4] {{ x: int[0 to 9] }} state {{ top: int[0 to 9] = 9 }}
             system s writes e {{ spawn e {{ x: 0 }} else {{ }} for i in e {{ if i.x < top {{ i.x += 1 }} }} }}
             system t writes top {{ top = {low} }} tick {{ s t }}"
        )
    };
    let rule = format!("{i} rule r for I: each k in e: k.x <= top");
    assert_eq!(failures(&g("0"), &rule), ["V12"]);
    assert!(failures(&g("min(top + 1, 9)"), &rule).is_empty());
    let u = "state { a: int[0 to 9] = 9 } system s writes a { if held(Key.A) { a = max(a - 1, 0) } } tick { s }";
    assert!(failures(u, &format!("{i} rule r for I: step a <= old(a)")).is_empty());
    assert_eq!(failures(u, &format!("{i} rule r for I: step a >= old(a)")), ["V11"]);
}

#[test]
fn indices_division_and_contracts() {
    let s = |i: &str| format!("array t[5]: int[0 to 9] = 0 state {{ k: int[0 to 9] = 0 }} system s writes t {{ {i} }} tick {{ s }}");
    assert_eq!(failures(&s("t[k] = 1"), ""), ["V02"]);
    assert!(failures(&s("if k < len(t) { t[k] = 1 }"), "").is_empty());
    assert_eq!(failures(&s("t[0] = 9 / k"), ""), ["V03"]);
    assert!(failures(&s("t[k % 5] = 9 / max(k, 1)"), "").is_empty());
    let f = |body: &str| format!("fn f(x: int[0 to 9]) -> int[0 to 20] requires x > 2 ensures result > x = {body} state {{ k: int[0 to 9] = 0 }}");
    assert!(failures(&format!("{} system s writes k {{ if k > 2 {{ k = f(k) - k }} else {{ k = 3 }} }} tick {{ s }}", f("x + 1")), "").is_empty());
    assert_eq!(failures(&format!("{} system s writes k {{ k = f(k) - k }} tick {{ s }}", f("x + 1")), ""), ["V07"]);
    assert_eq!(failures(&format!("{} system s writes k {{ k = 1 }} tick {{ s }}", f("x")), ""), ["V08"]);
}

#[test]
fn assume_is_used_but_reported() {
    let s = "state { a: int[0 to 10] = 0 } system s writes a { assume a < 10 \"이유\"  a += 1 } tick { s }";
    assert!(failures(s, "").is_empty());
    let p = program(s, "");
    let c = compile(&p, true);
    let (f, _) = sim::fuzz(&p, &c, 2, 100, &mut []);
    assert_eq!(f[0].v.code, "A01"); // 실행에서 거짓이면 들킨다
}

#[test]
fn front_end_refuses_misleading_code() {
    let st = "state { a: int[0 to 9] = 0 }";
    assert_eq!(errors(&format!("{st} system s writes a, b {{ a = 1 }} tick {{ s }}")), ["E020"]);
    assert_eq!(errors(&format!("{st} system s writes a {{ let a = 1 }} tick {{ s }}")), ["E020", "E011"]);
    assert_eq!(errors(&format!("{st} system s writes a {{ a = 1 }} tick {{ }}")), ["E026"]);
    assert_eq!(errors("enum M { A, B } state { m: M = M.A } system s writes m { match m { M.A => { m = M.B } } } tick { s }"), ["E021"]);
    assert_eq!(errors("action f() { do f() } tick { }"), ["E025"]);
    assert_eq!(errors("pool e[4] { x: int[0 to 9] } system s writes e { for i in e { spawn e { x: 1 } else { } } } tick { s }"), ["E022"]);
    assert_eq!(errors("state { a: int = 0 } tick { }"), ["E003"]);
}

// ───────────── 무작위 프로그램 ─────────────

struct Gen {
    r: Rng,
    vars: Vec<String>,
    elems: Vec<(String, &'static str)>,
    n: usize,
    loops: usize,
    impure: bool,
}

impl Gen {
    fn pick<'a>(&mut self, v: &[&'a str]) -> &'a str {
        v[self.r.below(v.len() as u64) as usize]
    }
    fn lit(&mut self) -> String {
        (self.r.below(9) as i64 - 2).to_string()
    }
    fn int(&mut self, d: u32) -> String {
        if d == 0 || self.r.below(4) == 0 {
            return match self.r.below(8) {
                0 | 1 => self.lit(),
                2 if !self.vars.is_empty() => {
                    let i = self.r.below(self.vars.len() as u64) as usize;
                    self.vars[i].clone()
                }
                3 | 4 if !self.elems.is_empty() => {
                    let i = self.r.below(self.elems.len() as u64) as usize;
                    let f = self.pick(&["x", "y", "id"]);
                    format!("{}.{f}", self.elems[i].0)
                }
                5 => format!("count({})", self.pick(&["p", "q"])),
                _ => self.pick(&["a", "b", "c"]).into(),
            };
        }
        let x = self.int(d - 1);
        let y = self.int(d - 1);
        match self.r.below(14) {
            0..=2 => format!("({x} + {y})"),
            3 | 4 => format!("({x} - {y})"),
            5 => format!("({x} * {y})"),
            6 => format!("({x} / {})", 1 + self.r.below(4)),
            7 => format!("({x} % {})", 1 + self.r.below(4)),
            8 => format!("({x} / max({y}, 1))"),
            9 => format!("max({x}, {y})"),
            10 => format!("min({x}, {y})"),
            11 => format!("abs({x})"),
            12 => {
                let c = self.bool(d - 1);
                format!("(if {c} then {x} else {y})")
            }
            _ => match self.r.below(4) {
                0 => format!("tbl[clamp({x}, 0, 3)]"),
                1 if self.impure => format!("arr[clamp({x}, 0, 4)]"),
                2 => format!("({x} % max({y}, 1))"),
                _ => format!("twice(clamp({x}, 0, 9))"),
            },
        }
    }
    fn bool(&mut self, d: u32) -> String {
        if d == 0 || self.r.below(5) == 0 {
            return match self.r.below(6) {
                0 => "f".into(),
                1 if self.impure => format!("held(Key.{})", self.pick(&["A", "Left"])),
                4 => {
                    let (x, y) = (self.int(0), self.int(0));
                    format!("grid[clamp({x}, 0, 4), clamp({y}, 0, 2)] {} '{}'", self.pick(&["==", "!="]), self.pick(&["#", ".", "o"]))
                }
                2 if !self.elems.is_empty() => {
                    let i = self.r.below(self.elems.len() as u64) as usize;
                    format!("{}.{}", self.elems[i].0, if self.r.below(2) == 0 { "alive" } else { "g" })
                }
                3 => format!("m {} M.{}", self.pick(&["==", "!="]), self.pick(&["A", "B", "C"])),
                _ => {
                    let (x, o, y) = (self.int(0), self.pick(&["<", "<=", ">", ">=", "==", "!="]), self.int(0));
                    format!("{x} {o} {y}")
                }
            };
        }
        match self.r.below(5) {
            0 => format!("({} and {})", self.bool(d - 1), self.bool(d - 1)),
            1 => format!("({} or {})", self.bool(d - 1), self.bool(d - 1)),
            2 => format!("(not ({}))", self.bool(d - 1)),
            _ => {
                let (x, o, y) = (self.int(d - 1), self.pick(&["<", "<=", ">", ">=", "==", "!="]), self.int(d - 1));
                format!("({x} {o} {y})")
            }
        }
    }
    /// 대체로 범위 안에 들도록 만든 값
    fn fitted(&mut self, lo: i64, hi: i64) -> String {
        let e = self.int(2);
        match self.r.below(5) {
            0 => e,
            1 => format!("max({e}, {lo})"),
            _ => format!("clamp({e}, {lo}, {hi})"),
        }
    }
    fn block(&mut self, d: u32) -> String {
        let (v, e) = (self.vars.len(), self.elems.len());
        let s = (0..1 + self.r.below(3)).map(|_| self.stmt(d)).collect::<Vec<_>>().join("\n");
        self.vars.truncate(v);
        self.elems.truncate(e);
        s
    }
    fn stmt(&mut self, d: u32) -> String {
        self.n += 1;
        let n = self.n;
        if d > 0 && self.r.below(4) == 0 {
            return self.frame(d, n);
        }
        match self.r.below(if d == 0 { 8 } else { 14 }) {
            0 | 1 => {
                let (v, lo, hi) = [("a", 0, 6), ("b", -3, 5), ("c", 1, 4)][self.r.below(3) as usize];
                format!("{v} = {}", self.fitted(lo, hi))
            }
            2 if self.r.below(2) == 0 => format!("do bump({})", self.fitted(0, 3)),
            2 => format!("f = {}", self.bool(1)),
            3 if self.r.below(2) == 0 => "do sweep()".into(),
            3 => format!("m = M.{}", self.pick(&["A", "B", "C"])),
            4 if !self.elems.is_empty() => {
                let i = self.r.below(self.elems.len() as u64) as usize;
                let e = self.elems[i].0.clone();
                match self.r.below(4) {
                    0 => format!("kill {e}"),
                    1 => format!("if {e}.alive {{ kill {e} }}"),
                    2 => format!("{e}.x = {}", self.fitted(0, 7)),
                    _ => format!("{e}.y = {}", self.fitted(-4, 4)),
                }
            }
            5 => {
                let e = if self.r.below(3) == 0 { "rand(-1 to 3)".into() } else { self.int(2) };
                self.vars.push(format!("v{n}"));
                format!("let v{n} = {e}")
            }
            6 => format!("arr[{}] = {}", self.fitted(0, 4), self.fitted(0, 4)),
            7 => {
                let g = self.bool(1);
                format!("assert {g} or {}", self.bool(1))
            }
            8 | 9 => {
                let c = self.bool(2);
                format!("if {c} {{ {} }} else {{ {} }}", self.block(d - 1), self.block(d - 1))
            }
            10 | 11 if self.loops < 3 => {
                self.loops += 1;
                let p = self.pick(&["p", "q"]);
                self.elems.push((format!("e{n}"), if p == "p" { "p" } else { "q" }));
                let b = self.block(d - 1);
                self.elems.pop();
                format!("for e{n} in {p} {{ {b} }}")
            }
            12 if self.loops < 3 => {
                self.loops += 1;
                let hi = self.int(0);
                self.vars.push(format!("i{n}"));
                let b = self.block(d - 1);
                self.vars.pop();
                format!("for i{n} in 0 to {hi} {{ {b} }}")
            }
            _ => {
                let p = if !self.elems.iter().any(|e| e.1 == "p") { "p" } else if !self.elems.iter().any(|e| e.1 == "q") { "q" } else { return "f = false".into() };
                let (x, y, g) = (self.fitted(0, 7), self.fitted(-4, 4), self.bool(1));
                format!("spawn {p} {{ x: {x}, y: {y}, g: {g} }} else {{ }}")
            }
        }
    }
    /// 값을 기억해 두고, 무언가 한 뒤, 그대로인지 묻는다. "무엇이 바뀌었는가"를 잊는 결함을 노린다.
    fn frame(&mut self, d: u32, n: usize) -> String {
        if !self.elems.is_empty() && self.r.below(2) == 0 {
            let i = self.r.below(self.elems.len() as u64) as usize;
            let e = self.elems[i].0.clone();
            if self.r.below(2) == 0 {
                let end = if self.r.below(2) == 0 { format!("kill {e}") } else { format!("assert {e}.alive") };
                return format!("if {e}.alive {{ {}\n{end} }}", self.block(d - 1));
            }
            let f = self.pick(&["x", "y"]);
            let op = self.pick(&["==", "<=", ">="]);
            return format!("let v{n} = {e}.{f}\n{}\nassert v{n} {op} {e}.{f}", self.block(d - 1));
        }
        let x = match self.r.below(6) {
            0 => format!("arr[clamp({}, 0, 4)]", self.pick(&["a", "b", "c"])),
            1 => "count(p)".into(),
            2 => "count(q)".into(),
            _ => self.pick(&["a", "b", "c"]).to_string(),
        };
        let op = self.pick(&["==", "<=", ">="]);
        format!("let v{n} = {x}\n{}\nassert v{n} {op} {x}", self.block(d - 1))
    }
    fn source(&mut self) -> (String, String) {
        let mut s = String::from(
            "game \"t\" { screen 64 64 }
             enum M { A, B, C }
             state { a: int[0 to 6] = 2  b: int[-3 to 5] = 0  c: int[1 to 4] = 1  f: bool = false  m: M = M.A }
             pool p[3] { x: int[0 to 7] y: int[-4 to 4] g: bool }
             pool q[2] { x: int[0 to 7] y: int[-4 to 4] g: bool }
             array arr[5]: int[0 to 4] = 1
             data tbl[4]: int[0 to 9] = [3, 1, 4, 1]
             map grid { \"##..o\" \"#...#\" \"o####\" }
             action bump(k: int[0 to 3]) { a = min(a + k, 6)  if a == 6 { arr[k] = 0 } }
             action sweep() { for w in p { if w.g { kill w } else { w.y = 0 } } b = -1 }
             fn twice(z: int[0 to 9]) -> int[0 to 18] ensures result >= z = z + z\n",
        );
        self.impure = true;
        let mut names = vec![];
        for i in 0..2 + self.r.below(2) {
            self.loops = 0;
            let b = self.block(3);
            s += &format!("system s{i} writes a {{\n{b}\n}}\n");
            names.push(format!("s{i}"));
        }
        self.impure = false;
        s += &format!("tick {{ {} }}\ndraw {{ }}\n", names.join(" "));
        let mut spec = String::from("intent I \"i\"\n");
        for i in 0..3 {
            let (v, k) = (self.pick(&["a", "b", "c", "count(p)", "count(q)"]), self.lit());
            let o = self.pick(&["<=", ">=", "!="]);
            spec += &match self.r.below(5) {
                0 => format!("rule r{i} for I: always {v} {o} {k}\n"),
                1 => format!("rule r{i} for I: always {} implies {v} {o} {k}\n", self.bool(1)),
                2 => format!("rule r{i} for I: step {v} {} old({v})\n", self.pick(&["<=", ">=", "=="])),
                3 => format!("rule r{i} for I: each z in {}: z.x {o} {k}\n", self.pick(&["p", "q"])),
                _ => {
                    let g = self.pick(&["a", "b", "c", "count(p)", "count(q)"]);
                    format!("rule r{i} for I: each z in {}: z.y {} {g} or z.g\n", self.pick(&["p", "q"]), self.pick(&["<=", ">=", "!="]))
                }
            };
        }
        (s, spec)
    }
}

/// writes는 진단의 hint를 그대로 따라 고친다 (AI가 하는 것처럼).
fn repair(src: &str, spec: &str) -> Option<Program> {
    let mut lines: Vec<String> = src.lines().map(String::from).collect();
    for _ in 0..3 {
        match load(&lines.join("\n"), spec) {
            Ok(p) => return Some(p),
            Err(ds) => {
                for d in ds {
                    if d.code != "E020" || !d.hint.starts_with("writes") {
                        // 아무것도 바꾸지 않는 system 등은 건너뛴다
                        if d.code == "E020" {
                            return None;
                        }
                        panic!("{} {} {}\n{}", d.code, d.at, d.message, lines.join("\n"));
                    }
                    let l = &mut lines[d.loc.line as usize - 1];
                    let at = l.find(" writes").unwrap();
                    *l = format!("{} {} {{", &l[..at], d.hint);
                }
            }
        }
    }
    None
}

/// 실행에서 처음 깨진 것은 증명기도 증명하지 못했어야 한다.
///
/// 증명은 앞선 의무가 지켜진다는 전제 위에 선다. VM은 each 규칙(V12)을 system이 끝날 때만
/// 보므로, 같은 단위에 증명 못 한 V12가 있으면 그것이 먼저 깨졌을 수 있다.
fn contradiction(obls: &[Obl], v: &crate::vm::Violation) -> bool {
    !obls.iter().any(|o| {
        let here = v.unit == "start" && o.unit.starts_with("start") || o.unit.starts_with(&format!("system {}", v.unit));
        !o.ok() && (here && o.code == "V12" || sim::same_place(o, v) && (here || o.unit.starts_with("fn ") || o.rule.is_none()))
    })
}

#[test]
fn verifier_never_contradicts_the_vm() {
    let n: u64 = std::env::var("MORU_FUZZ").ok().and_then(|s| s.parse().ok()).unwrap_or(300);
    let first: u64 = std::env::var("MORU_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(0);
    let (mut programs, mut proved, mut open, mut broken, mut unknown, mut clean, mut clean_proved) = (0, 0, 0, 0, 0, 0, 0);
    for seed in first..first + n {
        let mut g = Gen { r: Rng(seed), vars: vec![], elems: vec![], n: 0, loops: 0, impure: true };
        let (src, spec) = g.source();
        let Some(p) = repair(&src, &spec) else { continue };
        programs += 1;
        let obls = vc::verify_all(&p);
        proved += obls.iter().filter(|o| o.ok()).count();
        open += obls.iter().filter(|o| !o.ok()).count();
        unknown += obls.iter().filter(|o| matches!(o.status, vc::Status::Unknown(_))).count();
        for o in &obls {
            if let vc::Status::Unknown(w) = &o.status {
                assert!(!w.contains("커널"), "seed {seed}: {w}");
            }
        }
        let c = compile(&p, true);
        let mut seen = vec![false; p.rules.len()];
        let (found, _) = sim::fuzz(&p, &c, 24, 200, &mut seen);
        for f in &found {
            broken += 1;
            let left: Vec<_> = obls.iter().filter(|o| !o.ok()).map(|o| (o.code, o.loc.line, &o.unit, &o.rule)).collect();
            assert!(!contradiction(&obls, &f.v), "seed {seed}: 증명된 것이 깨짐: {:?}\n{}\n{src}\n{spec}\n미증명: {left:?}", f.v, f.json());
        }
        if found.is_empty() {
            clean += 1;
            clean_proved += obls.iter().all(|o| o.ok()) as usize;
        }
    }
    println!("프로그램 {programs}, 증명 {proved}, 미증명 {open} (한도 초과 {unknown}), 실행 위반 {broken}, 위반 없는 프로그램 {clean} 중 전부 증명 {clean_proved}");
    assert!(broken > n as usize / 4 || n < 50, "시험이 충분히 매섭지 않음");
}

/// 문서의 예제는 검증을 통과하는 하나의 게임이어야 한다.
#[test]
fn language_guide_example_is_verified() {
    let doc = include_str!("../docs/LANGUAGE.md").replace("\r\n", "\n");
    let blocks: Vec<&str> = doc.split("```moru\n").skip(1).map(|b| b.split("```").next().unwrap()).collect();
    assert_eq!(blocks.len(), 3);
    let p = load(&format!("{}\n{}", blocks[0], blocks[1]), blocks[2]).unwrap_or_else(|e| panic!("{}", crate::project::diags(&e)));
    let bad: Vec<_> = vc::verify_all(&p).into_iter().filter(|o| !o.ok()).map(|o| (o.code, o.loc, o.what)).collect();
    assert!(bad.is_empty(), "{bad:?}");
    let c = compile(&p, true);
    let mut seen = vec![false; p.rules.len()];
    assert!(sim::scenario(&p, &c, 0, &mut seen).error.is_none());
    let (t, _, broken) = sim::search(&p, &c, 0, std::time::Duration::from_secs(20));
    assert!(t.is_some() && broken.is_none());
}

/// 새 프로젝트의 견본도 검증을 통과해야 한다.
#[test]
fn template_is_verified() {
    let p = load(include_str!("../template/src/game.moru"), include_str!("../template/spec/spec.moru")).unwrap_or_else(|e| panic!("{}", crate::project::diags(&e)));
    assert!(vc::verify_all(&p).iter().all(|o| o.ok()));
}

/// 배포판은 검사 없이 돈다. 같은 입력이면 검사하는 실행과 상태, 소리, 화면이 똑같아야 한다.
#[test]
fn release_build_behaves_like_the_checked_one() {
    let mut games = vec![
        load(include_str!("../template/src/game.moru"), include_str!("../template/spec/spec.moru")),
        load(include_str!("../examples/cave/src/game.moru"), include_str!("../examples/cave/spec/spec.moru")),
        load(include_str!("../examples/bricks/src/game.moru"), include_str!("../examples/bricks/spec/spec.moru")),
    ];
    for seed in 0..300 {
        let mut g = Gen { r: Rng(seed + 7_000_000), vars: vec![], elems: vec![], n: 0, loops: 0, impure: true };
        let (src, spec) = g.source();
        games.extend(repair(&src, &spec).map(Ok));
    }
    let mut compared = 0u64;
    for (n, p) in games.into_iter().enumerate() {
        let p = p.unwrap_or_else(|e| panic!("{}", crate::project::diags(&e)));
        let (a, b) = (compile(&p, true), compile(&p, false));
        let mut r = Rng(n as u64);
        let (mut x, mut y) = (crate::vm::Vm::new(&a, 5, true), crate::vm::Vm::new(&b, 5, false));
        // 규칙이 깨지는 프로그램은 깨지기 전까지만 비교한다
        if x.begin().is_err() {
            continue;
        }
        y.begin().unwrap();
        let mut i = crate::vm::Input::default();
        for t in 0..if n < 3 { 3000 } else { 200 } {
            if r.below(12) == 0 {
                i = crate::vm::Input { keys: r.below(512) as _, mx: r.below(p.w as u64) as _, my: r.below(p.h as u64) as _ };
            }
            if x.tick(i).is_err() {
                break;
            }
            y.tick(i).unwrap();
            assert_eq!(x.mem, y.mem, "프로그램 {n}, 틱 {t}");
            assert_eq!(x.sounds, y.sounds);
            if n < 3 && t % 50 == 0 {
                let (mut c, mut d) = (crate::render::Canvas::new(p.w as _, p.h as _), crate::render::Canvas::new(p.w as _, p.h as _));
                x.draw(&mut c).unwrap();
                y.draw(&mut d).unwrap();
                assert!(c.px == d.px, "화면이 다름: 프로그램 {n}, 틱 {t}");
            }
            compared += 1;
        }
    }
    println!("비교한 틱 {compared}");
    assert!(compared > 10_000);
}
