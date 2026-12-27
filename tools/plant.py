# 검증기(src/vc.rs)에 결함을 하나씩 심고 시험이 잡는지 본다. 원본은 건드리지 않고 target/plant 의 사본에서만 작업한다.
#
#   python tools/plant.py              프로젝트 폴더에서. 30분쯤 걸린다
#   python tools/plant.py 별칭 합:     이름에 그 말이 들어간 것만
#
# "무작위"는 verifier_never_contradicts_the_vm 만으로 잡았는가, "단위"는 손으로 쓴 시험 몇 개가 잡았는가이다.
import os, shutil, subprocess, sys, time

sys.stdout.reconfigure(encoding="utf-8")
src = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
work = os.path.join(src, "target", "plant")

NUDGE = "        let d = add(b, a, -1);\n        if let V::I(d) = self.choose(w, on"
PLANTS = [
    ("반복이 count 변화를 잊음", "            w.g.cnt[*i] = self.fresh(0, p.pools[*i].cap as i128);", "            let _ = i;"),
    ("반복이 원소 필드 변화를 잊음", "                            e.f[*f] = self.typed(&p.pools[*pool].fields[*f].1);", "                            let _ = f;"),
    ("반복이 kill 을 잊음", "                    if m.kills.contains(&e.pool) {", "                    if false {"),
    ("반복이 배열 변화를 잊음", "            w.cells[*a] = Cells::default();\n        }\n        let moved", "            let _ = a;\n        }\n        let moved"),
    ("별칭 무시: 필드", "                        if other.pool == me.pool && (i, j) != (top, *slot) {", "                        if false && other.pool == me.pool && (i, j) != (top, *slot) {"),
    ("별칭 무시: kill", "                        if other.pool != me.pool {\n                            continue;", "                        if other.pool != me.pool || (i, j) != (top, *slot) {\n                            continue;"),
    ("별칭 무시: 배열의 칸", "            let x = self.choose(w, hit, &v, &k.v);\n            known.push(Known { v: x, ..k });", "            known.push(k);"),
    ("each 규칙: 전역 변화 무시", "            if moved && self.dry == 0 {", "            if false && moved && self.dry == 0 {"),
    ("each 규칙: spawn 검사 빠짐", "                    self.element_ok(&mut a, &el, loc);", "                    let _ = &el;"),
    ("each 규칙: 합의 변화를 무시", " || sums.iter().any(|i| old.sum[*i] != w.g.sum[*i]);", " || sums.iter().any(|_| false);"),
    ("한 칸 차이: < 를 <= 로", "    l.c += 1;\n    le(l)", "    le(l)"),
    ("나눗셈 나머지 상한 오류", "leq(a, &add(&bq, &con(b.c - 1), 1))", "leq(a, &add(&bq, &con((b.c - 2).max(0)), 1))"),
    ("갈래 합치기에서 값 하나를 잃음", "                x.push(same(&out, v));", "                x.push(same(&out, &vs[0])); let _ = v;"),
    ("추론한 불변식의 보존을 안 봄", "                if self.holds(&t, &f) {\n                    kept.push(c);", "                if true || self.holds(&t, &f) {\n                    kept.push(c);"),
    ("action 의 효과를 반복이 잊음", "                    self.mods(&d.body.stmts, &d.body.locals, m, true);", "                    let _ = d;"),
    ("표: 사각형을 한 칸 넓게", "                if to < max {\n                    f.push(lt(&con(to as i128), l));", "                if to < max {\n                    f.push(lt(&con(to as i128 + 1), l));"),
    ("합동: 같은 표의 다른 칸도 같다고 봄", "lt(&a.2, &b.2), lt(&b.2, &a.2), same", "same"),
    ("합동: 몫의 순서를 거꾸로", "out.push(or(vec![lt(b, a), leq(p, r)]));", "out.push(or(vec![lt(b, a), leq(r, p)]));"),
    ("마지막 갈래 하나를 증명하지 않음", "            if !is_false(&c) {\n                let mut x = w.clone();", "            if !is_false(&c) && self.out.iter().all(|o| o.rule.is_none()) {\n                let mut x = w.clone();"),
    ("묶을 때 실패를 버림", "                    (Status::Proved { .. }, _) | (Status::Unknown(_), Status::Failed) => *x = o,", "                    (Status::Unknown(_), Status::Failed) => *x = o,"),
    ("합: 옛 값을 빼지 않음", NUDGE, NUDGE.replace("add(b, a, -1)", "{ let _ = a; b.clone() }")),
    ("합: 죽은 원소도 센다", "        let on = a.or(b).map_or(yes(), |e| e.alive.clone());", "        let on = yes();"),
    ("합: 범위 밖의 칸도 센다", "            let on = self.inside(*k, &at);\n            self.nudge", "            let on = yes();\n            self.nudge"),
    ("합: 나머지 자리를 하나 덜 센다", "        let others = add(&self.size(&w.g, k), &con(1), -1);", "        let others = add(&self.size(&w.g, k), &con(2), -1);"),
    ("합: 상태가 바뀌어도 그대로라고 봄", "                if up && down {\n                    old", "                if up || down {\n                    old"),
    ("합: 본문이 읽는 개수가 바뀌어도 그대로", "        for k in &shaken {\n            w.g.sum[*k] = self.any_sum(w, *k);", "        for k in &shaken {\n            let _ = k;"),
    ("합: fill 이 자리마다 다른 값을 같다고 봄", "only_index(self.sums[k].body, self.sums[k].slot, self.p) {", "true {"),
    ("합: 반복이 합의 변화를 잊음", "        for k in &moved {\n            w.g.sum[*k] = self.any_sum(&mut w, *k);", "        for k in &moved {\n            let _ = k;"),
    ("합: 바꾸기 전의 합으로 관계를 적음", "        for (k, b) in ks.iter().zip(&before) {\n            let after = self.term(w, *k, &at);", "        self.reshare(w, &ks);\n        for (k, b) in ks.iter().zip(&before) {\n            let after = self.term(w, *k, &at);"),
    ("합: 본문이 계산 가능한지 안 봄", "        let v = self.ev(w, &a.body);\n        w.facts.truncate(n);", "        self.dry += 1; let v = self.ev(w, &a.body); self.dry -= 1;\n        w.facts.truncate(n);"),
    ("칸: 쓴 칸을 잊고 나머지와 같다고 봄", "        for k in w.cells[a].known.clone().iter().filter(|k| k.wrote) {", "        for k in w.cells[a].known.clone().iter().filter(|_| false) {"),
    ("칸: 한 갈래만 쓴 칸을 잊음", "            let lost = outs", "            let lost = false && outs"),
    ("칸: 갈래를 맞출 때 쓰지 않은 갈래의 값을 옛 값으로 봄", "                    if let Some(v) = self.derive(o, a, i) {", "                    if let Some(v) = Some(self.old_cell(a, i)) {"),
    ("칸: 오래된 칸을 버리고도 나머지를 안다고 봄", "                if k.wrote {\n                    w.cells[a].rest = Rest::Unknown;", "                if false {\n                    w.cells[a].rest = Rest::Unknown;"),
    ("칸: 반복이 바꾼 배열을 옛 값 그대로라고 봄", "            w.cells[*a] = Cells::default();\n        }\n        let moved", "            w.cells[*a] = Cells { known: vec![], rest: Rest::Old };\n        }\n        let moved"),
    ("칸: 옛 칸을 읽을 때 지금 칸을 봄", "if self.in_old {\n                    self.old_cell(*a, &i)", "if false {\n                    self.old_cell(*a, &i)"),
]

base = open(os.path.join(src, "src/vc.rs"), encoding="utf-8").read()
os.makedirs(work, exist_ok=True)
for d in ["src", "assets", "template", "skill", "docs", "examples", "genres", "tests", "benches"]:
    shutil.copytree(os.path.join(src, d), os.path.join(work, d), dirs_exist_ok=True)
for f in ["Cargo.toml", "Cargo.lock", "THIRD_PARTY_NOTICES.md"]:
    shutil.copy(os.path.join(src, f), work)

want = sys.argv[1:]
jobs = [("(결함 없음)", "", "")] + [p for p in PLANTS if not want or any(x in p[0] for x in want)]
caught = by_random = 0
for name, a, b in jobs:
    if a and base.count(a) != 1:
        print("자리를 못 찾음:", name, base.count(a), flush=True)
        continue
    s = base.replace(a, b) if a else base
    if "한 갈래만" in name:
        s = s.replace("            self.align(&mut outs, a);\n", "            let _ = a;\n")
    if "추론한" in name:  # 정식 의무로 다시 증명하는 것까지 함께 빼야 결함이다
        s = s.replace("            for c in &cands {\n                let f = self.cand(&mut h, &entry, c);", "            for c in cands.iter().take(0) {\n                let f = self.cand(&mut h, &entry, c);")
    open(os.path.join(work, "src/vc.rs"), "w", encoding="utf-8", newline="\n").write(s)
    env = {**os.environ, "MORU_FUZZ": os.environ.get("MORU_FUZZ", "3000")}
    t = time.time()
    r = subprocess.run(["cargo", "test", "--release", "--", "--nocapture", "tests::"], cwd=work, capture_output=True, env=env)
    out = (r.stdout + r.stderr).decode("utf-8", "replace")
    if "could not compile" in out:
        print("컴파일 실패:", name, out[-900:], flush=True)
        continue
    failed = [l.split("test ")[1].split()[0] for l in out.splitlines() if "test " in l and l.endswith("FAILED") and "..." in l]
    rnd = any("never_contradicts" in f for f in failed)
    unit = [f for f in failed if "never" not in f]
    caught += bool(failed) and bool(a)
    by_random += rnd and bool(a)
    print("기준" if not a else "잡음" if failed else "놓침", name, "| 무작위:", "잡음" if rnd else "못 잡음", "| 단위:", len(unit), f"| {time.time() - t:.0f}초", flush=True)
print(f"{len(jobs) - 1}종 중 {caught}종 잡음, 무작위 시험만으로 {by_random}종")
