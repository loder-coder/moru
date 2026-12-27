//! 검증기 시험. 핵심은 `verifier_never_contradicts_the_vm`: 무작위 프로그램에서
//! 증명된 의무가 실제 실행에서 깨지는 일이 한 번도 없어야 한다.

use crate::code::compile;
use crate::ir::Program;
use crate::sim::{self, Rng};
use crate::vc::{self, Obl};

fn load(src: &str, spec: &str) -> Result<Program, Vec<crate::diag::Diag>> {
    crate::check::load(&[("src".into(), src.into(), false), ("spec".into(), spec.into(), true)], &Default::default()).1
}

fn program(src: &str, spec: &str) -> Program {
    let src = format!("game \"t\" {{ screen 64 64 }}\n{src}\ndraw {{ }}");
    load(&src, spec).unwrap_or_else(|e| panic!("{}", crate::project::diags(&e)))
}

/// 증명되지 않은 의무의 코드들
/// 증명되지 않은 의무들. 한도에 걸려 끝난 것은 결론이 아니므로 시험으로 치지 않는다:
/// 검증기가 틀려도 똑같이 "증명 못 함"으로 보여서 시험이 헛돈다.
fn failures(src: &str, spec: &str) -> Vec<&'static str> {
    let all = vc::verify_all(&program(src, spec));
    for o in &all {
        assert!(!matches!(o.status, vc::Status::Unknown(_)), "한도에 걸린 시험: {} {}\n{src}", o.code, o.what);
    }
    let mut v: Vec<_> = all.iter().filter(|o| !o.ok()).map(|o| o.code).collect();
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

/// 집계 규칙: 맞는 코드는 증명되고, 한 군데만 틀려도 잡힌다.
#[test]
fn sums_over_arrays() {
    let i = "intent I \"\"";
    // 보석 줍기: 센 수 = 표시된 칸 수. 상한 9까지 저절로 따라온다
    let gems = |body: &str| {
        format!(
            "state {{ gems: int[0 to 9] = 0  at: int[0 to 8] = 0 }} array got[9]: bool = false
             system take writes gems, got, at {{ at = (at + 1) % 9  {body} }} tick {{ take }}"
        )
    };
    let rule = format!("{i} rule r for I: always gems == count(i in 0 to 8: got[i])");
    assert!(failures(&gems("if held(Key.A) and not got[at] { got[at] = true  gems += 1 }"), &rule).is_empty());
    assert!(failures(&gems("if held(Key.A) { if not got[at] { gems += 1 } got[at] = true }"), &rule).is_empty());
    assert_eq!(failures(&gems("if held(Key.A) { got[at] = true  gems = min(gems + 1, 9) }"), &rule), ["V10"]);
    assert!(failures(&gems("if held(Key.B) { fill got = false  gems = 0 }"), &rule).is_empty());
    assert_eq!(failures(&gems("if held(Key.B) { fill got = false }  gems = gems"), &rule), ["V10"]);
    // 반복 안에서 주워도 된다
    let near = "for k in 0 to 8 { if abs(k - at) <= 1 and not got[k] { got[k] = true  gems += 1 } }";
    assert!(failures(&gems(near), &rule).is_empty());
    assert_eq!(failures(&gems(&near.replace("and not got[k]", "and gems < 9")), &rule), ["V10"]);
    // 줄지 않는다
    let grows = format!("{i} rule r for I: step count(i in 0 to 8: got[i]) >= old(count(i in 0 to 8: got[i]))");
    assert!(failures(&gems("got[at] = true gems = 1"), &grows).is_empty());
    assert_eq!(failures(&gems("got[at] = not got[at] gems = 1"), &grows), ["V11"]);

    // 자리 바꾸기는 개수와 합을 지킨다
    let swap = |b: &str| {
        format!(
            "state {{ x: int[0 to 5] = 0  y: int[0 to 5] = 3 }} array b[6]: int[0 to 3] = [0, 1, 1, 2, 3, 3]
             system s writes b, x, y {{ x = rand(0 to 5)  y = rand(0 to 5)  let t = b[x]  b[x] = b[y]  b[y] = {b} }} tick {{ s }}"
        )
        .replace("writes b, x, y", "writes b, random, x, y")
    };
    let kept = format!("{i} rule n for I: always count(k in 0 to 5: b[k] == 1) == 2 rule s for I: always sum(k in 0 to 5: b[k]) == 10");
    assert!(failures(&swap("t"), &kept).is_empty());
    assert_eq!(failures(&swap("b[x]"), &kept), ["V10", "V10"]);

    // 가방: 무게 한도
    let bag = |guard: &str| {
        format!(
            "array bag[4]: int[0 to 5] = 0 data heavy[6]: int[0 to 40] = [0, 5, 10, 15, 30, 40]
             fn weight(k: int[0 to 5]) -> int[0 to 40] = heavy[k]
             system s writes bag {{ for k in 0 to 3 {{ if held(Key.A) and bag[k] == 0 and {guard} {{ bag[k] = 2 }} }} }} tick {{ s }}"
        )
    };
    let light = format!("{i} rule r for I: always sum(k in 0 to 3: weight(bag[k])) <= 25");
    assert!(failures(&bag("sum(k2 in 0 to 3: weight(bag[k2])) <= 15"), &light).is_empty());
    assert_eq!(failures(&bag("sum(k2 in 0 to 3: weight(bag[k2])) <= 20"), &light), ["V10"]);
}

/// 모든 칸에 대한 규칙과, 본문이 전역 상태를 함께 읽는 경우 (지뢰찾기)
#[test]
fn all_over_arrays() {
    let i = "intent I \"\"";
    let mines = |open: &str, again: &str| {
        format!(
            "enum M {{ Play, Over }} state {{ m: M = M.Play  at: int[0 to 15] = 0 }}
             array mine[16]: bool = false array seen[16]: bool = false
             system lay writes mine, at, random {{ at = rand(0 to 15)  if not seen[at] {{ mine[at] = true }} }}
             system open when m == M.Play and pressed(Key.A) writes seen, m {{ {open} }}
             system again when m == M.Over and pressed(Key.Start) writes seen, mine, m {{ {again} }}
             tick {{ lay open again }}"
        )
    };
    let rule = format!("{i} rule r for I: always all(k in 0 to 15: seen[k] and mine[k] implies m == M.Over)");
    let (open, again) = ("seen[at] = true  if mine[at] { m = M.Over }", "fill seen = false  fill mine = false  m = M.Play");
    assert!(failures(&mines(open, again), &rule).is_empty());
    assert!(failures(&mines("if mine[at] { m = M.Over } seen[at] = true", again), &rule).is_empty());
    assert_eq!(failures(&mines("seen[at] = true  if mine[0] { m = M.Over }", again), &rule), ["V10"]);
    assert_eq!(failures(&mines(open, "fill mine = false  mine[3] = true  m = M.Play  seen[0] = false"), &rule), ["V10"]);
    assert_eq!(failures(&mines(open, "m = M.Play  seen[0] = false  mine[0] = false"), &rule), ["V10"]);
}

/// 풀의 원소를 세는 규칙
#[test]
fn sums_over_pools() {
    let i = "intent I \"\"";
    let game = |body: &str| {
        format!(
            "pool e[6] {{ boss: bool  hp: int[0 to 9] }} state {{ alive_boss: bool = false }}
             system s writes e, alive_boss {{ {body} }} tick {{ s }}"
        )
    };
    let one = format!("{i} rule r for I: always count(z in e: z.boss) <= 1");
    let guard = "if not any(q in e: q.boss) { spawn e { boss: true, hp: 9 } else { } } else { spawn e { boss: false, hp: 1 } else { } }";
    let rest = "alive_boss = any(q3 in e: q3.boss)";
    assert!(failures(&game(&format!("{guard} {rest}")), &one).is_empty());
    assert_eq!(failures(&game(&format!("spawn e {{ boss: count(e) == 3, hp: 1 }} else {{ }} {rest}")), &one), ["V10"]);
    // 상태가 개수를 정확히 따라간다
    let flag = format!("{i} rule r for I: always alive_boss == any(z in e: z.boss)");
    let whole = |kill: &str| game(&format!("{guard} for w in e {{ if w.hp == 0 {{ {kill} }} else {{ w.hp -= 1 }} }} {rest}"));
    assert!(failures(&whole("kill w"), &flag).is_empty());
    assert!(failures(&whole("kill w"), &one).is_empty());
    assert_eq!(failures(&whole("w.boss = true"), &one), ["V10"]);
    assert_eq!(failures(&game(&format!("{rest} {guard}")), &flag), ["V10"]);
    // 같은 원소를 두 이름으로 바꿔도 한 번만 센다
    let twin = "for a in e { for b in e { if a.boss and not b.boss { a.boss = false  b.boss = true } } }";
    assert!(failures(&game(&format!("{twin} {guard} {rest}")), &one).is_empty());
    assert_eq!(failures(&game(&format!("{} {guard} {rest}", twin.replace("a.boss = false", "a.hp = 0"))), &one), ["V10"]);
    // 모두 / 합
    let all = format!("{i} rule r for I: always all(z in e: z.boss implies z.hp > 0) rule s for I: always sum(z in e: z.hp) <= 9 * count(e)");
    assert!(failures(&game(&format!("{guard} for w in e {{ if w.hp > 1 {{ w.hp -= 1 }} else {{ kill w }} }} {rest}")), &all).is_empty());
    assert_eq!(failures(&whole("kill w"), &all), ["V10"]);
}

#[test]
fn sums_refused_in_rules() {
    let src = "game \"t\" { screen 64 64 } array b[9]: int[0 to 9] = 0 state { a: int[0 to 9] = 0 } system s writes b { b[a] = a } tick { s } draw { }";
    let codes = |rule: &str| load(src, &format!("intent I \"\" rule r for I: {rule}")).err().unwrap_or_default().iter().map(|d| d.code).collect::<Vec<_>>();
    assert!(codes("always all(i in 0 to 8: b[i] <= 9)").is_empty());
    assert_eq!(codes("always all(i in 0 to 7: b[i] <= b[i + 1])"), ["E030"]);
    assert_eq!(codes("always all(i in 0 to 2: any(j in 0 to 2: b[j] == i))"), ["E030"]);
    assert_eq!(codes("step count(i in 0 to 8: b[i] == old(b[i])) >= 0"), ["E030", "E027"][..1]);
    assert_eq!(codes("always count(i in b: b[i] == 0) > 0"), ["E016"]);
    // 입력은 틱이 시작할 때 바뀌므로, 규칙이 읽으면 "규칙은 늘 성립한다"는 가정이 거짓이 된다
    assert_eq!(codes("always a == 0 or mouse_x >= 0"), ["E019"]);
    assert_eq!(codes("always a == 0 or held(Key.A)"), ["E019"]);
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

/// 범위 밖의 칸과 이미 죽은 원소는 합에 들지 않는다. 바꾸어도 합은 그대로여야 한다.
#[test]
fn sums_ignore_what_is_outside() {
    let spec = "intent I \"i\"\nrule r for I: always n == sum(i in 1 to 3: a[i])\n";
    let s = |at: u32, by: u32| format!("array a[5]: int[0 to 1] = 0 state {{ n: int[0 to 3] = 0 }} system s writes a, n {{ if a[{at}] == 0 {{ a[{at}] = 1  n = min(n + {by}, 3) }} }} tick {{ s }}");
    for at in 0..5 {
        let inside = (1..=3).contains(&at) as u32;
        assert!(failures(&s(at, inside), spec).is_empty(), "{at}");
        assert_eq!(failures(&s(at, 1 - inside), spec), ["V10"], "{at}");
    }
    // 죽인 뒤에 필드를 바꾼다
    let spec = "intent I \"i\"\nrule r for I: always n == count(e in p: e.g)\n";
    let s = |after: &str| {
        format!(
            "pool p[4] {{ g: bool }} state {{ n: int[0 to 4] = 0 }}
             system s writes p, n {{ n = 0  clear p  spawn p {{ g: false }} else {{ }}  for e in p {{ if not e.g {{ kill e  e.g = true  {after} }} }} }} tick {{ s }}"
        )
    };
    assert!(failures(&s(""), spec).is_empty());
    assert_eq!(failures(&s("n = min(n + 1, 4)"), spec), ["V10"]);
}

/// 채운 값은 같아도 본문이 자리 번호를 읽으면 자리마다 값이 다르다.
#[test]
fn fill_adds_up_place_by_place() {
    let s = "array a[4]: int[0 to 1] = 0 state { n: int[0 to 9] = 0 } system s writes a, n { if n == 0 { fill a = 1  n = 6 } } tick { s }";
    let rule = |r: &str| failures(s, &format!("intent I \"i\"\nrule r for I: always {r}\n"));
    assert!(rule("n == sum(i in 0 to 3: a[i] * i)").is_empty());
    assert_eq!(rule("sum(i in 0 to 3: a[i] * i) != 6"), ["V10"]);
    assert_eq!(rule("n == sum(i in 0 to 3: a[i]) + 2 or n == 0"), Vec::<&str>::new());
    assert_eq!(rule("n == sum(i in 0 to 3: a[i])"), ["V10"]);
}

/// step 규칙의 old(배열[칸]) 은 system이 시작할 때 그 칸의 값이다.
#[test]
fn step_rules_see_old_cells() {
    let s = |body: &str| {
        format!("array a[10]: int[0 to 5] = 0 state {{ k: int[0 to 9] = 0  n: int[0 to 9] = 0 }} system s writes n {{ n = 1 }} system t writes a, k {{ k = (k + 1) % 10  {body} }} tick {{ s t }}")
    };
    let up = "if a[k] < 5 { a[k] += 1 }";
    let all = "for i in 0 to 9 { if a[i] > 1 { a[i] -= 1 } }";
    let check = |body: &str, r: &str| {
        let mut v = failures(&s(body), &format!("intent I \"i\"\nrule r for I: step {r}\n"));
        v.dedup(); // 두 system이 함께 어길 수 있다
        v
    };
    for ok in ["old(a[3]) == old(a[3])", "a[3] >= old(a[3])", "a[3] <= old(a[3]) + 1", "a[old(k)] >= old(a[k])", "old(a[3]) == 5 implies a[3] == 5", "a[3] == old(a[3]) or k == 3"] {
        assert!(check(up, ok).is_empty(), "{ok}");
    }
    for bad in ["a[3] == old(a[3])", "a[k] >= old(a[k])", "a[k] == old(a[k])", "a[3] > old(a[3]) or k != 3", "a[k] >= old(a[3])"] {
        assert_eq!(check(up, bad), ["V11"], "{bad}");
    }
    // 반복이 모든 칸을 훑어도, 반복 전에 알던 칸이 그대로라는 것은 스스로 찾는다
    assert!(check(&format!("if a[2] == 0 {{ {all}  assert a[2] == 0 }}"), "old(a[2]) == 0 implies a[2] == 0").is_empty());
    assert_eq!(check(&format!("if a[2] == 3 {{ {all}  assert a[2] == 3 }}"), "n >= old(n) - 9"), ["V09"]);
    assert_eq!(check(all, "a[2] == old(a[2])"), ["V11"]);
}

/// 어느 칸인지 모르는 쓰기가 많으면 오래된 것부터 잊는다. 잊은 칸에 대해 안다고 하면 안 된다.
#[test]
fn many_unknown_writes_are_not_forgotten_wrongly() {
    // i0 보다 뒤의 칸만 더 쓴다. 갈래가 없어서, 틀린 것을 믿는다면 한도에 걸리지 않고 증명해 버린다
    let s = |n: usize, first: &str, check: &str| {
        let more: String = (1..n).map(|i| format!("let i{i} = rand(0 to 99)  a[i{i}] = 1 ")).collect();
        let others = (1..n).map(|i| format!("i0 >= i{i}")).collect::<Vec<_>>().join(" or ");
        format!("array a[100]: int[0 to 1] = 0 system s writes a, random {{ let i0 = rand(0 to 99) {first} {more} assert {others} or {check} }} tick {{ s }}")
    };
    for (first, right, wrong) in [("fill a = 0  a[i0] = 1", "a[i0] == 1", "a[i0] == 0"), ("let was = a[i0]  a[i0] = 1 - was", "a[i0] == 1 - was", "a[i0] == was")] {
        assert!(failures(&s(6, first, right), "").is_empty(), "{first}"); // 이 꼴의 물음이 풀이기의 힘이 닿는 곳인지
        assert_eq!(failures(&s(12, first, wrong), ""), ["V09"], "{first}");
    }
}

/// 채운 뒤 한 갈래에서만 바꾼 칸은, 합친 뒤에 값을 안다고 하면 안 된다.
#[test]
fn cells_written_in_one_branch_are_unknown_after() {
    let s = |els: &str, check: &str| {
        format!(
            "array a[4]: int[0 to 3] = 0 state {{ k: int[0 to 3] = 0 }}
             system s writes a {{ fill a = 1  if pressed(Key.A) {{ a[k] = 2 }} {els} assert {check} }} tick {{ s }}"
        )
    };
    assert_eq!(failures(&s("", "a[k] == 1"), ""), ["V09"]);
    assert_eq!(failures(&s("", "a[2] == 1"), ""), ["V09"]);
    assert!(failures(&s("", "a[k] >= 1"), "").is_empty());
    assert!(failures(&s("else { a[k] = 3 }", "a[k] >= 2 and (k == 2 or a[2] == 1)"), "").is_empty());
    assert_eq!(failures(&s("else { a[k] = 3 }", "a[k] == 2"), ""), ["V09"]);
    // 두 갈래가 서로 다른, 그러나 같을 수도 있는 칸을 바꾼다
    assert_eq!(failures(&s("else { a[1] = 3 }", "a[k] <= 2"), ""), ["V09"]);
    assert!(failures(&s("else { a[1] = 3 }", "a[k] <= 2 or k == 1"), "").is_empty());
    // 갈래마다 다른 값으로 채운다
    assert!(failures(&s("else { fill a = 3 }", "a[0] == a[3] or k == 0 or k == 3"), "").is_empty());
    assert_eq!(failures(&s("else { fill a = 3 }", "a[0] == 1 or k == 0"), ""), ["V09"]);
}

/// 집계의 본문에서 하는 계산도 보통 계산처럼 의무가 된다.
#[test]
fn sum_bodies_must_be_computable() {
    let s = |e: &str| format!("array a[5]: int[0 to 4] = 0 pool p[3] {{ x: int[0 to 9] }} state {{ n: int[0 to 9] = 0 }} system s writes n {{ if {e} {{ n = 1 }} }} tick {{ s }}");
    assert_eq!(failures(&s("any(i in 0 to 4: 8 / a[i] == 2)"), ""), ["V03"]);
    assert_eq!(failures(&s("count(i in 0 to 4: a[i + 1] == 2) > 1"), ""), ["V02"]);
    assert_eq!(failures(&s("all(e in p: a[e.x] == 2)"), ""), ["V02"]);
    assert!(failures(&s("any(i in 0 to 4: a[i] > 0 and 8 / a[i] == 2)"), "").is_empty());
    assert!(failures(&s("all(e in p: e.x > 4 or a[e.x] == 2)"), "").is_empty());
}

/// 같은 프로그램은 언제 검사해도 같은 증명을 얻는다. 시간이나 해시 순서에 기대면 판정이 흔들린다.
#[test]
fn verdicts_do_not_depend_on_luck() {
    let p = load(include_str!("../examples/cave/src/game.moru"), include_str!("../examples/cave/spec/spec.moru")).unwrap_or_else(|e| panic!("{}", crate::project::diags(&e)));
    let run = || vc::verify_all(&p).iter().map(|o| (o.loc, format!("{:?}", o.status))).collect::<Vec<_>>();
    let first = run();
    assert!(first.iter().all(|o| o.1.starts_with("Proved")));
    for _ in 0..3 {
        assert_eq!(first, run());
    }
}

/// 저장된 값은 켤 때 범위 안의 무엇이든 될 수 있다. 초깃값만 보고 증명하면 안 된다.
#[test]
fn saved_values_are_unknown_at_start() {
    let s = |start: &str| {
        format!(
            "save {{ best: int[0 to 100] = 0 }} state {{ score: int[0 to 100] = 0 }} {start}
             system up when pressed(Key.A) writes score, best {{ score = min(score + 1, 100)  best = max(best, score) }}
             tick {{ up }}"
        )
    };
    let spec = |r: &str| format!("intent I \"i\"\nrule r for I: {r}\n");
    assert!(failures(&s(""), &spec("always best >= score")).is_empty());
    assert!(failures(&s(""), &spec("step best >= old(best)")).is_empty());
    assert_eq!(failures(&s(""), &spec("always best == score")), ["V10"]);
    assert_eq!(failures(&s(""), &spec("always best <= 50 or score > 50")), ["V10"]);
    assert!(failures(&s("start { if best > 50 { best = 50 } }"), &spec("always best <= 50 or score > 50")).is_empty());

    // 실행도 같은 것을 본다: 무작위 저장값으로 켜 보면 재현된다
    let p = program(&s(""), &spec("always best <= 50 or score > 50"));
    let (found, _) = sim::fuzz(&p, &compile(&p, true), 24, 20, &mut [false]);
    assert!(found.iter().any(|f| f.json()["save"].as_str().is_some_and(|s| s.starts_with("best="))));

    // 껐다 켜면 save 만 남는다
    let keep = "scenario back for I { press Key.A  press Key.A  restart  expect best == 2 and score == 0  press Key.A  expect best == 2 and score == 1 }";
    let p = program(&s(""), &format!("intent I \"i\"\n{keep}"));
    assert!(sim::scenario(&p, &compile(&p, true), 0, &mut []).error.is_none());
    let p = program(&s(""), &format!("intent I \"i\"\n{}", keep.replace("score == 0", "score == 2")));
    assert_eq!(sim::scenario(&p, &compile(&p, true), 0, &mut []).error.map(|e| e.code), Some("S01"));
}

#[test]
fn music_starts_changes_and_stops() {
    let s = "music calm { tempo: 90, volume: 20, square: \"C4 - E4 . | G4 - - -\", drum: \"k . s h\" }
      music fast { triangle: \"Bb3 C#4\" }
      start { play calm }
      system pick { if pressed(Key.A) { play fast } if pressed(Key.B) { stop music } } tick { pick }";
    // 소리처럼 음악도 규칙이 볼 수 없는 장식이므로 writes 에 적지 않는다
    let p = program(s, "");
    assert!(vc::verify_all(&p).iter().all(|o| o.ok()));
    assert_eq!((p.musics[0].tempo, p.musics[0].voices.len(), p.musics[0].voices[0].1.len()), (90, 2, 8));
    use crate::ir::Beat::*;
    assert_eq!(p.musics[0].voices[0].1[..4], [Note(60), Hold, Note(64), Rest]);
    assert_eq!(p.musics[1].voices[0].1, [Note(58), Note(61)]);
    let c = compile(&p, false);
    let mut vm = crate::vm::Vm::new(&c, 1, false);
    vm.begin().unwrap();
    let mut go = |keys| {
        vm.tick(crate::vm::Input { keys, ..Default::default() }).unwrap();
        vm.music
    };
    assert_eq!([go(0), go(1 << 4), go(0), go(1 << 5), go(0)], [Some(0), Some(1), Some(1), None, None]);

    for bad in ["H4", "C9", "C", "C#", "4", "ㄱ4", "c4", "k"] {
        assert_eq!(errors(&format!("music m {{ square: \"C4 {bad}\" }} tick {{ }}")), ["E013"], "{bad}");
    }
    for bad in ["drum: \"C4\"", "square: \"\"", "tempo: 5, square: \"C4\"", "tempo: 90"] {
        assert_eq!(errors(&format!("music m {{ {bad} }} tick {{ }}")), ["E013"], "{bad}");
    }
    assert_eq!(errors("music m { flute: \"C4\" square: \"C4\" } tick { }"), ["E010"]);
}

/// 처음 쓰는 AI가 실제로 틀렸던 것들. 메시지가 고칠 곳을 가리켜야 한다.
#[test]
fn hints_point_at_the_fix() {
    let hint = |body: &str| {
        let src = format!("game \"t\" {{ screen 64 64 }}\n{body}\ndraw {{ }}");
        let d = load(&src, "").err().unwrap().remove(0);
        format!("{} {} {}", d.code, d.message, d.hint)
    };
    let st = "state { n: int[0 to 9] = 0 }";
    assert!(hint(&format!("{st} system s writes n {{ var found = false }} tick {{ s }}")).contains("var found: bool"));
    assert!(hint(&format!("{st} action a() ensures n > 0 {{ n = 1 }} tick {{ }}")).contains("assert"));
    let h = hint(&format!("{st} system s writes n {{ for c in 0 to 9 keep n <= c {{ n = c }} }} tick {{ s }}"));
    assert!(h.contains("도는 변수 `c`") && h.contains("var"), "{h}");
    assert!(hint(&format!("{st} music m {{ square: \"C4\" }} system s writes n {{ if playing(m) {{ n = 1 }} }} tick {{ s }}")).starts_with("E019"));
    // 지역 이름은 그 안에서만 산다
    let ok = format!("{st} fn f(x: int[0 to 9]) -> int[0 to 9] = x fn g(x: int[0 to 9]) -> int[0 to 9] = f(x) action a(x: int[0 to 9]) {{ n = g(x) }} system s writes n, random {{ var r: int[0 to 9] = rand(0 to 9) do a(r) }} tick {{ s }}");
    assert_eq!(errors(&ok), Vec::<&str>::new());
    assert_eq!(errors(&format!("{st} fn f(n: int[0 to 9]) -> bool = n > 1 tick {{ }}")), ["E011"]);
}

/// 시나리오는 무슨 음악이 나오는지도 확인하고, 껐다 켜도 틱을 이어 센다.
#[test]
fn scenarios_hear_music_and_count_ticks() {
    let s = "music calm { square: \"C4\" } state { on: bool = false } system s writes on { if pressed(Key.A) { on = not on } if on { play calm } else { stop music } } tick { s }";
    let run = |steps: &str| {
        let p = program(s, &format!("intent I \"i\"\nscenario m for I {{ {steps} }}"));
        assert!(vc::verify_all(&p).iter().all(|o| o.ok()));
        let r = sim::scenario(&p, &compile(&p, true), 0, &mut []);
        (r.error.map(|e| e.code), r.ticks)
    };
    assert_eq!(run("wait 3 expect not playing(calm) press Key.A expect playing(calm) restart wait 4 expect not playing(calm)"), (None, 9));
    assert_eq!(run("wait 3 expect playing(calm)"), (Some("S01"), 3));
}

#[test]
fn pictures_become_sprites() {
    // 4x2: 빨강 초록 파랑 흰색 / 투명 옅은것 검정 회색
    let px: [[u8; 4]; 8] = [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255], [255; 4], [0; 4], [9, 9, 9, 100], [0, 0, 0, 255], [128, 128, 128, 200]];
    let mut file = vec![];
    let mut e = png::Encoder::new(&mut file, 4, 2);
    e.set_color(png::ColorType::Rgba);
    e.write_header().unwrap().write_image_data(px.as_flattened()).unwrap();
    // 색상표 PNG도 읽는다
    let mut small = vec![];
    let mut e = png::Encoder::new(&mut small, 2, 1);
    e.set_color(png::ColorType::Indexed);
    e.set_palette(vec![1, 2, 3, 4, 5, 6]);
    e.write_header().unwrap().write_image_data(&[1, 0]).unwrap();

    let art = crate::check::Art::from([
        ("a.png".to_string(), crate::picture::decode(&file)),
        ("b.png".to_string(), crate::picture::decode(&small)),
        ("bad.png".to_string(), crate::picture::decode(b"hello")),
    ]);
    let load = |decl: &str| {
        let s = format!("game \"t\" {{ screen 64 64 }} {decl} state {{ w: int[0 to 9] = 0 }} system s writes w {{ w = width(a) }} tick {{ s }} draw {{ image(a, 0, 0) }}");
        crate::check::load(&[("s".into(), s, false)], &art).1
    };
    // 완전히 투명한 점은 하나의 값이고, 비치는 점은 맨 앞 두 자리에 투명한 정도(255 - 알파)를 갖는다
    let none = u32::MAX;
    let a = &load("sprite a = \"a.png\"").unwrap().sprites[0];
    assert_eq!((a.w, a.h, &a.px[..]), (4, 2, &[0xff0000, 0xff00, 0xff, 0xffffff, none, 0x9b090909, 0, 0x37808080][..]));
    let a = &load("sprite a = \"a.png\" cut (1, 0, 2, 2)").unwrap().sprites[0];
    assert_eq!((a.w, a.h, &a.px[..]), (2, 2, &[0xff00, 0xff, 0x9b090909, 0][..]));
    assert_eq!(load("sprite a = \"b.png\"").unwrap().sprites[0].px, [0x040506, 0x010203]);
    let fail = |decl: &str| load(decl).err().unwrap().iter().map(|d| (d.code, d.hint.clone())).collect::<Vec<_>>();
    assert_eq!(fail("sprite a = \"a.png\" cut (3, 0, 2, 2)")[0].0, "E013");
    assert_eq!(fail("sprite a = \"bad.png\"")[0].0, "E031");
    assert!(fail("sprite a = \"c.png\"")[0].1.contains("a.png, b.png"));
}

#[test]
fn front_end_refuses_misleading_code() {
    let st = "state { a: int[0 to 9] = 0 }";
    assert_eq!(errors(&format!("{st} system s writes a, b {{ a = 1 }} tick {{ s }}")), ["E020"]);
    assert_eq!(errors(&format!("{st} system s {{ a = 1 }} tick {{ s }}")), ["E020"]);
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
        if self.r.below(8) == 0 {
            return self.gather(false);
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
        if self.r.below(8) == 0 {
            return self.gather(true);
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
    /// 집계 식. truth면 any/all, 아니면 count/sum
    fn gather(&mut self, truth: bool) -> String {
        self.n += 1;
        let k = format!("k{}", self.n);
        let op = self.pick(&["<", "<=", ">", ">=", "==", "!="]);
        let v = match self.r.below(4) {
            0 => self.pick(&["a", "b", "c"]).to_string(),
            1 => format!("count({})", self.pick(&["p", "q"])),
            _ => self.lit(),
        };
        let (over, cond, val) = if self.r.below(2) == 0 {
            let over = self.pick(&["0 to 4", "0 to 4", "1 to 3", "2 to 4", "3 to 3"]).to_string();
            let cond = match self.r.below(8) {
                0 => format!("brr[{k}]"),
                1 => format!("brr[{k}] and arr[{k}] {op} {v}"),
                2 => format!("not brr[{k}] or m == M.{}", self.pick(&["A", "B", "C"])),
                3 => format!("arr[{k}] {op} {k}"),
                4 => format!("big(arr[{k}])"),
                5 => format!("full({k})"),
                _ => format!("arr[{k}] {op} {v}"),
            };
            let val = match self.r.below(5) {
                0 => format!("arr[{k}] * {k}"),
                1 => format!("(if brr[{k}] then arr[{k}] else {v})"),
                2 => format!("tbl[min(arr[{k}], 3)]"),
                _ => format!("arr[{k}]"),
            };
            (over, cond, val)
        } else {
            let over = self.pick(&["p", "q"]).to_string();
            let cond = match self.r.below(6) {
                0 => format!("{k}.g"),
                1 => format!("{k}.g and {k}.x {op} {v}"),
                2 => format!("{k}.x {op} {k}.y"),
                3 => format!("{k}.id {op} {v}"),
                _ => format!("{k}.x {op} {v}"),
            };
            let val = self.pick(&["x", "y", "x", "id"]);
            (over, cond, format!("{k}.{val}"))
        };
        match (truth, self.r.below(3)) {
            (true, 0) => format!("any({k} in {over}: {cond})"),
            (true, _) => format!("all({k} in {over}: {cond})"),
            (_, 0) => format!("sum({k} in {over}: {val})"),
            _ => format!("count({k} in {over}: {cond})"),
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
            6 => match self.r.below(6) {
                0 => format!("fill arr = {}", self.fitted(0, 4)),
                1 => format!("fill brr = {}", self.bool(1)),
                2 | 3 => format!("brr[{}] = {}", self.fitted(0, 4), self.bool(1)),
                _ => format!("arr[{}] = {}", self.fitted(0, 4), self.fitted(0, 4)),
            },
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
                let p = if !self.elems.iter().any(|e| e.1 == "p") {
                    "p"
                } else if !self.elems.iter().any(|e| e.1 == "q") {
                    "q"
                } else {
                    return "f = false".into();
                };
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
    fn header() -> String {
        "game \"t\" { screen 64 64 }
         enum M { A, B, C }
         state { a: int[0 to 6] = 2  c: int[1 to 4] = 1  f: bool = false }
         save { b: int[-3 to 5] = 0  m: M = M.A }
         pool p[3] { x: int[0 to 7] y: int[-4 to 4] g: bool }
         pool q[2] { x: int[0 to 7] y: int[-4 to 4] g: bool }
         array arr[5]: int[0 to 4] = [1, 0, 1, 3, 1]
         array brr[5]: bool = false
         data tbl[4]: int[0 to 9] = [3, 1, 4, 1]
         map grid { \"##..o\" \"#...#\" \"o####\" }
         action bump(k: int[0 to 3]) { a = min(a + k, 6)  if a == 6 { arr[k] = 0 } }
         action sweep() { for w in p { if w.g { kill w } else { w.y = 0 } } b = -1 }
         fn big(z: int[0 to 4]) -> bool = z >= a
         fn full(z: int[0 to 4]) -> bool = arr[z] > 1 or brr[z]
         fn twice(z: int[0 to 9]) -> int[0 to 18] ensures result >= z = z + z\n"
            .into()
    }
    fn source(&mut self) -> (String, String) {
        if self.r.below(3) != 0 {
            return self.focused();
        }
        let mut s = Gen::header();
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
            spec += &self.rule(i);
        }
        (s, spec)
    }
    fn rule(&mut self, i: usize) -> String {
        let (v, k) = (self.pick(&["a", "b", "c", "count(p)", "count(q)"]), self.lit());
        let o = self.pick(&["<=", ">=", "!="]);
        let at = |g: &mut Gen| g.pick(&["0", "3", "c", "clamp(a, 0, 4)", "min(b + 3, 4)", "old(c)", "old(clamp(a, 0, 4))"]).to_string();
        match self.r.below(12) {
            9 => format!("rule r{i} for I: step arr[{}] {} old(arr[{}])\n", at(self), self.pick(&["<=", ">=", "=="]), self.pick(&["0", "3", "c", "clamp(a, 0, 4)"])),
            10 => format!("rule r{i} for I: step old(brr[{}]) implies {}\n", self.pick(&["1", "c", "clamp(a, 0, 4)"]), self.bool(1)),
            11 => {
                let j = at(self);
                format!("rule r{i} for I: step arr[{j}] {} old(arr[{}]) or brr[{j}]\n", self.pick(&["<=", ">=", "=="]), self.pick(&["0", "3", "c"]))
            }
            0 => format!("rule r{i} for I: always {v} {o} {k}\n"),
            1 => format!("rule r{i} for I: always {} implies {v} {o} {k}\n", self.bool(1)),
            2 => format!("rule r{i} for I: step {v} {} old({v})\n", self.pick(&["<=", ">=", "=="])),
            3 => format!("rule r{i} for I: each z in {}: z.x {o} {k}\n", self.pick(&["p", "q"])),
            4 => {
                let g = self.pick(&["a", "b", "c", "count(p)", "count(q)"]);
                format!("rule r{i} for I: each z in {}: z.y {} {g} or z.g\n", self.pick(&["p", "q"]), self.pick(&["<=", ">=", "!="]))
            }
            5 => {
                let g = self.gather(false);
                format!("rule r{i} for I: step {g} {} old({g})\n", self.pick(&["<=", ">=", "=="]))
            }
            6 => format!("rule r{i} for I: each z in {}: z.x {o} {}\n", self.pick(&["p", "q"]), self.gather(false)),
            7 => format!("rule r{i} for I: always {}\n", self.gather(true)),
            _ => format!("rule r{i} for I: always {} {o} {k}\n", self.gather(false)),
        }
    }

    /// 무언가를 바꾸는 문장 하나
    fn change(&mut self, inside: bool) -> String {
        let n = self.r.below(if self.elems.is_empty() { 7 } else { 14 });
        let e = if self.elems.is_empty() { String::new() } else { self.elems[self.r.below(self.elems.len() as u64) as usize].0.clone() };
        let s = match n {
            0 => format!("a = {}", self.fitted(0, 6)),
            1 => format!("m = M.{}", self.pick(&["A", "B", "C"])),
            2 => format!("do bump({})", self.fitted(0, 3)),
            3 => format!("arr[{}] = {}", self.fitted(0, 4), self.fitted(0, 4)),
            4 => format!("brr[{}] = {}", self.fitted(0, 4), self.bool(1)),
            5 if self.r.below(2) == 0 => format!("fill arr = {}", self.fitted(0, 4)),
            5 => format!("fill brr = {}", self.bool(1)),
            6 if inside => "do sweep()".into(),
            6 => format!("clear {}", self.pick(&["p", "q"])),
            7 | 8 => format!("if {e}.alive {{ kill {e} }}"),
            9 => format!("{e}.g = {}", self.bool(1)),
            10 => format!("{e}.y = {}", self.fitted(-4, 4)),
            _ => format!("{e}.x = {}", self.fitted(0, 7)),
        };
        if self.r.below(3) == 0 {
            format!("if {} {{ {s} }}", self.bool(1))
        } else {
            s
        }
    }
    /// 바뀌는지 지켜볼 값
    fn watched(&mut self) -> String {
        if !self.elems.is_empty() && self.r.below(2) == 0 {
            let e = self.elems[self.r.below(self.elems.len() as u64) as usize].0.clone();
            return format!("{e}.{}", self.pick(&["x", "x", "y"]));
        }
        match self.r.below(6) {
            0 => "a".into(),
            1 => format!("arr[{}]", self.r.below(5)),
            2 => format!("count({})", self.pick(&["p", "q"])),
            _ => self.gather(false),
        }
    }
    /// 값을 보고, 한 가지를 (반복해서) 바꾸고, 그대로인지 묻는 짧은 프로그램.
    /// 긴 프로그램은 엉뚱한 위반에서 먼저 멈추므로, 반복·별칭·each 규칙의 결함은 여기서 드러난다.
    fn focused(&mut self) -> (String, String) {
        self.impure = true;
        // 규칙을 지키는 원소만 생기게 해서, 깨진다면 시험할 system이 깬 것이 되게 한다
        let keep = [
            "{x} <= a",
            "{x} <= a + 1",
            "{y} <= c or {g}",
            "{x} >= count(q)",
            "{x} + b <= 7",
            "{g} implies {x} >= b",
            "{x} <= count(k0 in 0 to 4: arr[k0] > 0) + 2",
            "{x} <= 5",
            "{g} or m != M.B",
            "{y} <= count(k0 in p: k0.g) + 1",
        ];
        let rule = self.pick(&keep);
        let with = |x: &str, y: &str, g: &str| rule.replace("{x}", x).replace("{y}", y).replace("{g}", g);
        let mut s = Gen::header();
        s += &format!(
            "system feed writes p, q, random {{ let nx = rand(0 to 7)  let ny = rand(-4 to 4)  let ng = rand(0 to 1) == 1
               if {} {{ spawn p {{ x: nx, y: ny, g: ng }} else {{ }} }}
               if ny > 2 {{ spawn q {{ x: nx, y: ny, g: ng }} else {{ }} }} }}\n",
            with("nx", "ny", "ng")
        );
        self.n += 1;
        let n = self.n;
        let mut b = String::new();
        let outer = self.r.below(4);
        if outer < 3 {
            let p = if self.r.below(4) == 0 { "q" } else { "p" };
            self.elems.push((format!("o{n}"), p));
            b += &format!("for o{n} in {p} {{ ");
        }
        let v = self.watched();
        b += &format!("let v{n} = {v}\n");
        let inner = self.r.below(4);
        if inner < 3 {
            let p = if self.r.below(4) == 0 { "q" } else { "p" };
            if inner == 0 {
                b += &format!("for j{n} in 0 to {} {{ ", self.r.below(3));
                self.vars.push(format!("j{n}"));
            } else {
                b += &format!("for i{n} in {p} {{ ");
                self.elems.push((format!("i{n}"), p));
            }
        }
        for _ in 0..1 + self.r.below(2) {
            b += &self.change(outer < 3 || inner < 3);
            b += "\n";
        }
        if inner < 3 {
            b += "}\n";
            if inner == 0 {
                drop(self.vars.pop())
            } else {
                drop(self.elems.pop())
            }
        }
        b += &match self.r.below(5) {
            0 if outer < 3 => format!("if o{n}.alive {{ kill o{n} }}\n"),
            1 if outer < 3 => format!("kill o{n}\n"),
            2 => format!("a = {}\n", self.fitted(0, 6)),
            _ => format!("assert v{n} {} {v}\n", self.pick(&["==", "==", "<=", ">="])),
        };
        if outer < 3 {
            b += "}";
            self.elems.pop();
        }
        s += &format!("system s0 writes a {{\n{b}\n}}\ntick {{ feed s0 }}\ndraw {{ }}\n");
        let mut spec = String::from("intent I \"i\"\n");
        self.impure = false;
        if self.r.below(2) == 0 {
            spec += &format!("rule r0 for I: each z in p: {}\n", with("z.x", "z.y", "z.g"));
        }
        if self.r.below(2) == 0 {
            spec += &self.rule(1);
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
                    assert!(d.code == "E020", "{} {} {}\n{}", d.code, d.at, d.message, lines.join("\n"));
                    let l = &mut lines[d.loc.line as usize - 1];
                    let at = l.find(" writes").unwrap_or(l.len() - 2);
                    let none = d.hint.starts_with('`'); // 아무것도 바꾸지 않는 system
                    *l = format!("{} {} {{", &l[..at], if none { "" } else { &d.hint });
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
    let n: u64 = std::env::var("MORU_FUZZ").ok().and_then(|s| s.parse().ok()).unwrap_or(600);
    let first: u64 = std::env::var("MORU_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(0);
    // 프로그램, 증명, 미증명, 한도 초과, 실행 위반, 위반 없는 프로그램, 그중 전부 증명
    let total = std::sync::Mutex::new([0usize; 7]);
    let next = std::sync::atomic::AtomicU64::new(first);
    let one = |seed: u64| {
        let mut g = Gen { r: Rng(seed), vars: vec![], elems: vec![], n: 0, loops: 0, impure: true };
        let (src, spec) = g.source();
        let Some(p) = repair(&src, &spec) else { return };
        let obls = vc::verify_all(&p);
        let mut t = [1, 0, 0, 0, 0, 0, 0];
        for o in &obls {
            t[if o.ok() { 1 } else { 2 }] += 1;
            if let vc::Status::Unknown(w) = &o.status {
                t[3] += 1;
                assert!(!w.contains("커널"), "seed {seed}: {w}");
            }
        }
        let c = compile(&p, true);
        let mut seen = vec![false; p.rules.len()];
        let (found, _) = sim::fuzz(&p, &c, 24, 200, &mut seen);
        t[4] = found.len();
        for f in &found {
            let left: Vec<_> = obls.iter().filter(|o| !o.ok()).map(|o| (o.code, o.loc.line, &o.unit, &o.rule)).collect();
            assert!(!contradiction(&obls, &f.v), "seed {seed}: 증명된 것이 깨짐: {:?}\n{}\n{src}\n{spec}\n미증명: {left:?}", f.v, f.json());
        }
        if found.is_empty() {
            t[5] = 1;
            t[6] = obls.iter().all(|o| o.ok()) as usize;
        }
        total.lock().unwrap().iter_mut().zip(t).for_each(|(a, b)| *a += b);
    };
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get()) {
            s.spawn(|| loop {
                let seed = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if seed >= first + n {
                    return;
                }
                one(seed);
            });
        }
    });
    let [programs, proved, open, unknown, broken, clean, all] = total.into_inner().unwrap();
    println!("프로그램 {programs}, 증명 {proved}, 미증명 {open} (한도 초과 {unknown}), 실행 위반 {broken}, 위반 없는 프로그램 {clean} 중 전부 증명 {all}");
    assert!(broken > n as usize / 4 || n < 50, "시험이 충분히 매섭지 않음");
}

/// 재생, 효과, 카메라, 음량, 섞기, 도는 타일을 쓰는 짧은 프로그램. 엔진이 풀어 쓴 문장(묶음)을 증명기가 빠뜨리면 여기서 드러난다
struct Shows {
    r: Rng,
    /// 지금 돌고 있는 원소
    of: Option<&'static str>,
}

impl Shows {
    fn pick(&mut self, v: &[&'static str]) -> &'static str {
        v[self.r.below(v.len() as u64) as usize]
    }
    /// 재생을 가진 것과 그 클립 하나
    fn held(&mut self) -> (String, &'static str) {
        match self.of {
            Some(e) if self.r.below(3) > 0 => (format!("{e}.look"), self.pick(&["blob.x", "blob.y"])),
            _ => ("look".into(), self.pick(&["hero.a", "hero.b", "hero.c", "hero.d"])),
        }
    }
    fn test(&mut self) -> String {
        let (h, clip) = self.held();
        match self.r.below(7) {
            0 => format!("{h} == {clip}"),
            1 => format!("{h} != {clip}"),
            2 => format!("{h}.frame {} {}", self.pick(&["==", "<=", ">", "!="]), self.r.below(3)),
            3 => format!("{h}.{}", self.pick(&["fresh", "looped"])),
            4 => format!("look.{}", self.pick(&["ended", "done"])),
            5 => format!("a {} {}", self.pick(&["<", ">=", "=="]), self.r.below(5)),
            _ => self.pick(&["held(Key.A)", "view.x > 3", "f"]).into(),
        }
    }
    fn change(&mut self) -> String {
        let (h, clip) = self.held();
        let s = match self.r.below(11) {
            0..=3 => format!("{h} = {clip}"),
            10 => format!("board[a % 4] = {}", self.pick(&["(board[a % 4] + 1) % 3", "a % 3", "2"])),
            4 => format!("restart {h}"),
            5 => format!("{h}.speed = {}", self.pick(&["0", "50", "100", "a * 60", "400"])),
            6 => format!("flash {h} #white for a"),
            7 => format!("blink {h} for {}", self.r.below(9)),
            8 => "a = (a + 1) % 7".into(),
            _ => "f = not f".into(),
        };
        if self.r.below(3) == 0 {
            format!("if {} {{ {s} }}", self.test())
        } else {
            s
        }
    }
    /// 값을 보고, (돌면서) 바꾸고, 그대로인지 묻는다
    fn body(&mut self) -> String {
        let mut s = String::new();
        let outer = self.r.below(2) == 0;
        if outer {
            self.of = Some("o");
            s += "for o in foes { ";
        }
        let (h, clip) = self.held();
        let (v, op) = match self.r.below(4) {
            0 => (format!("(if {h} == {clip} then 1 else 0)"), "=="),
            1 => ("view.x".into(), "=="),
            2 => (format!("{h}.speed"), "=="),
            _ => (format!("{h}.frame"), self.pick(&["==", "<=", ">="])),
        };
        s += &format!("let v = {v}\n");
        let inner = self.r.below(3);
        s += ["for i in 0 to 2 { ", "for e in foes { ", ""][inner as usize];
        let was = self.of;
        if inner == 1 && self.r.below(2) == 0 {
            self.of = Some("e");
        }
        for _ in 0..1 + self.r.below(2) {
            s += &(self.change() + "\n");
        }
        self.of = was;
        s += if inner < 2 { "}\n" } else { "" };
        s += &match self.r.below(3) {
            0 => format!("assert {}\n", self.test()),
            _ => format!("assert v {op} {v}\n"),
        };
        self.of = None;
        s + if outer { "}" } else { "" }
    }
    /// 0~100 이어야 하는 자리에 적을 식. 셋에 하나쯤은 벗어날 수 있다
    fn percent(&mut self) -> &'static str {
        self.pick(&["a * 10", "a * 16", "a * 17", "if f then 0 else 100", "look.frame * 50", "look.frame * 51", "100 - a * 17", "count(foes) * 33", "clamp(view.x, 0, 100)", "board[a % 4] * 50"])
    }
    fn source(&mut self) -> (String, String) {
        let once = self.pick(&["", "once"]);
        let every = self.pick(&["1", "2", "[1, 3, 2]"]);
        let when = self.pick(&["", "when f", "when a < 4"]);
        let camera = self.pick(&["", "bounds: (0, 0, 90, 70)", "bounds: (a, 0, 40, 40)  shake: a", "ease: 3  dead: 6", "speed: a  snap: f"]);
        let [loud, mute, deep, thin] = [0; 4].map(|_| self.percent());
        let src = format!(
            "game \"t\" {{ screen 64 64 }} array board[4]: int[0 to 2] = 0  mixer {{ music: {loud}  master: {mute} }}
             tiles land = board wide 2 size 4 {{ 1 = blob.x  2 = join [blob.x, pic1, pic0, pic1] }} sprite pic0 {{ \"R\" }} sprite pic1 {{ \"G\" }}
             anim hero {when} {{ a = pic0  b = [pic0, pic1, pic0] every {every} {once}  c = [pic1, pic0] every 2 once  d = flip b }}
             anim blob {{ x = [pic0, pic1] every 2  y = pic1 }}
             state {{ a: int[0 to 6] = 2  f: bool = false  look: hero = hero.b }}
             pool foes[3] {{ n: int[0 to 9]  look: blob }}
             camera view {{ follow: (a * 20, 30)  {camera} }}
             start {{ spawn foes {{ n: 1, look: blob.x }} else {{ }} spawn foes {{ n: 2, look: blob.y }} else {{ }} }}
             system s0 writes a {{\n{}\n}}
system s1 writes a {{\n{}\n}}
             tick {{ s0 s1 }} draw {{ in view {{ tiles(land)  blend Alpha {deep} {{ image(look, 0, 0)  for g in foes {{ blend Additive {thin} {{ image(g.look, g.n, 0) }} }} }} }} }}",
            self.body(),
            self.body()
        );
        let mut spec = String::from("intent I \"i\"\n");
        for i in 0..3 {
            let (n, op) = (self.r.below(3), self.pick(&["<=", ">=", "!=", "=="]));
            let clip = self.pick(&["hero.a", "hero.b", "hero.c", "hero.d"]);
            spec += &match self.r.below(6) {
                0 => format!("rule r{i} for I: always look.frame {op} {n}\n"),
                1 => format!("rule r{i} for I: always look != {clip}\n"),
                2 => format!("rule r{i} for I: always look == {clip} implies look.frame {op} {n}\n"),
                3 => format!("rule r{i} for I: step look.frame {op} old(look.frame)\n"),
                4 => format!("rule r{i} for I: each z in foes: z.look.frame {op} {n}\n"),
                _ => format!("rule r{i} for I: each z in foes: z.look == blob.{} or z.look.frame {op} {n}\n", self.pick(&["x", "y"])),
            };
        }
        (src, spec)
    }
}

#[test]
fn playback_and_cameras_never_contradict_the_vm() {
    let n: u64 = std::env::var("MORU_FUZZ").ok().and_then(|s| s.parse().ok()).unwrap_or(600);
    let first: u64 = std::env::var("MORU_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(0);
    let next = std::sync::atomic::AtomicU64::new(first);
    // 프로그램, 증명된 의무, 증명되지 않은 의무, 실행에서 깨진 것
    let total = std::sync::Mutex::new([0usize; 4]);
    let one = |seed: u64| {
        let (src, spec) = Shows { r: Rng(seed + 1), of: None }.source();
        let p = repair(&src, &spec).unwrap_or_else(|| panic!("seed {seed}: 컴파일되지 않음\n{src}\n{spec}"));
        let obls = vc::verify_all(&p);
        let c = compile(&p, true);
        let (found, _) = sim::fuzz(&p, &c, 24, 120, &mut vec![false; p.rules.len()]);
        for f in &found {
            assert!(!contradiction(&obls, &f.v), "seed {seed}: 증명된 것이 깨짐: {:?}\n{}\n{src}\n{spec}", f.v, f.json());
        }
        let ok = obls.iter().filter(|o| o.ok()).count();
        total.lock().unwrap().iter_mut().zip([1, ok, obls.len() - ok, found.len()]).for_each(|(a, b)| *a += b);
    };
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get()) {
            s.spawn(|| loop {
                let seed = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if seed >= first + n {
                    return;
                }
                one(seed);
            });
        }
    });
    let [programs, proved, open, broken] = total.into_inner().unwrap();
    println!("프로그램 {programs}, 증명 {proved}, 미증명 {open}, 실행 위반 {broken}");
    assert!(broken > n as usize / 4 || n < 50, "시험이 충분히 매섭지 않음: {broken}");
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
    let effort = sim::Effort { time: std::time::Duration::from_secs(20), ticks: u64::MAX, threads: 4 };
    let r = sim::search(&p, &c, 0, effort, None);
    assert!(r.trace.is_some() && r.broken.is_none());
    // 스레드 하나로 정해진 양만 찾으면 언제나 같은 답이 나온다
    let once = |known: Option<&sim::Trace>| {
        let r = sim::search(&p, &c, 0, sim::Effort { ticks: 100_000, threads: 1, ..effort }, known);
        (r.trace.map(|t| (t.seed, t.show())), r.ticks)
    };
    assert_eq!(once(None), once(None));
    // 통하는 기록을 주면 그대로 따라가서 바로 닿는다
    let t = r.trace.unwrap();
    let (_, n) = once(Some(&t));
    assert!(n <= t.len() as u64 + 15, "{n}");
}

/// 새 프로젝트의 견본도 검증을 통과해야 한다.
#[test]
fn template_is_verified() {
    let p = load(include_str!("../template/src/game.moru"), include_str!("../template/spec/spec.moru")).unwrap_or_else(|e| panic!("{}", crate::project::diags(&e)));
    assert!(vc::verify_all(&p).iter().all(|o| o.ok()));
}

/// 실행 파일에 붙인 게임은 꺼내도 똑같다: 음악, 저장, 그림까지.
#[test]
fn packed_games_survive() {
    let p = load(include_str!("../template/src/game.moru"), include_str!("../template/spec/spec.moru")).unwrap_or_else(|e| panic!("{}", crate::project::diags(&e)));
    let c = compile(&p, false);
    let d = crate::bundle::unpack(&crate::bundle::pack(b"not an exe".to_vec(), &c)).unwrap();
    assert_eq!(serde_json::to_value(&c).unwrap(), serde_json::to_value(&d).unwrap());
    assert!(d.musics.len() == 1 && d.saves[0].name == "best");
    assert!(crate::bundle::unpack(b"not a game").is_none());
}

/// 승인은 규칙이 쓰는 이름의 뜻까지 잠근다. 저장되는 값인지 아닌지도 뜻이다.
#[test]
fn accepted_specs_notice_changes() {
    let dir = std::env::temp_dir().join(format!("moru-lock-{}", std::process::id()));
    let src = include_str!("../template/src/game.moru");
    let put = |src: &str| {
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::create_dir_all(dir.join("spec")).unwrap();
        std::fs::write(dir.join("src/game.moru"), src).unwrap();
        std::fs::write(dir.join("spec/spec.moru"), include_str!("../template/spec/spec.moru")).unwrap();
        crate::project::open(&dir).unwrap().ok().unwrap()
    };
    let changes = |p: crate::project::Project| match p.lock() {
        crate::project::Lock::None => vec!["없음".to_string()],
        crate::project::Lock::Same => vec![],
        crate::project::Lock::Changed(d) => d,
    };
    let p = put(src);
    assert_eq!(changes(put(src)), ["없음"]);
    p.accept().unwrap();
    assert!(changes(put(src)).is_empty());
    assert!(changes(put(&src.replace("play boom", ""))).is_empty()); // 코드만 바뀐 것은 상관없다
    let d = changes(put(&src.replace("save {", "state {")));
    assert!(d.len() == 1 && d[0].contains("best"), "{d:?}");
    let d = changes(put(&src.replace("const GOAL = 300", "const GOAL = 200")));
    assert!(d.iter().any(|x| x.contains("GOAL")), "{d:?}");
    std::fs::remove_dir_all(&dir).unwrap();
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
