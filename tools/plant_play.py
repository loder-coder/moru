# 켜 둔 게임, 관찰, 파일 울타리, MCP 에 결함을 하나씩 심고 시험이 잡는지 본다. 검증기는 plant.py 가 한다.
# 원본은 건드리지 않고 target/plant-play-* 의 사본에서만 작업한다. 전체 8분쯤.
#
#   python tools/plant_play.py [이름의 일부 ..]
import os, shutil, subprocess, sys, time
from concurrent.futures import ThreadPoolExecutor

sys.stdout.reconfigure(encoding="utf-8")
src = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
work = os.path.join(src, "target", "plant-play")
SIDES = 2  # 함께 도는 사본의 수

LIB = ["--lib", "--", "watch::", "session::", "fence::", "art::"]
SAFE = ["--test", "security"]
MCP = ["--test", "mcp"]
PLANTS = [
    ("디딤돌: 망가진 것을 알아채지 못함", "session.rs", "        self.sum == Mark::sum(t, &self.now, &self.goals)", "        let _ = t;\n        true", LIB),
    ("디딤돌: 차도 버리지 않음", "session.rs", "        while self.all.len() > most {", "        while self.all.len() > most * 1000 {", LIB),
    ("디딤돌: 음악을 합에서 빼먹음", "session.rs", "m.music.map_or(0, |x| x as u64 + 1)", "0", LIB),
    ("관찰: 앞의 줄을 가리킴", "vm.rs", "partition_point(|l| (l.at as usize) < *pc);", "partition_point(|l| (l.at as usize) + 1 < *pc);", LIB),
    ("관찰: 보고 있던 원소를 잊음", "vm.rs", "                    near.push(self.regs[fp + slot as usize] as u32);", "                    let _ = slot;", LIB),
    ("관찰: fill 을 적지 않음", "vm.rs", "                    if WATCH {\n                        (b..b + n)", "                    if false {\n                        (b..b + n)", LIB),
    ("관찰: 한꺼번에 지운 원소를 적지 않음", "vm.rs", "for i in 0..if WATCH { p.cap } else { 0 } {", "for i in 0..0 * p.cap {", LIB),
    ("관찰: 거짓이라 이른 조건을 참이라고 함", "watch.rs", "if l.kind == Wrap::Else { format!(\"{} 아님\", self.row(l.loc)) } else", "if false { String::new() } else", LIB),
    ("지표: 반응이 한 틱 늦음", "watch.rs", "        let n = Some(n as u32 + 1);", "        let n = Some(n as u32 + 2);", LIB),
    ("지표: 구간의 끝에 걸린 기대도 어긋났다고 함", "watch.rs", "filter(|t| t + w <= to).collect();", "filter(|t| t + w <= to + 1000).collect();", LIB),
    ("지표: 가려진 원소를 보인다고 함", "watch.rs", "        s.visible += 1;", "        s.visible += 1;\n        out.iter_mut().for_each(|s| s.visible += 1);\n        let s = &mut out[*id as usize - 1];", LIB),
    ("지표: 까닭이 바뀌어도 이어진 것으로 봄", "watch.rs", "if x.1 != why {", "if false && x.1 != why {", LIB),
    ("살펴볼 곳: 깜빡임도 말함", "watch.rs", "const BLINK: u64 = 15;", "const BLINK: u64 = 0;", ["--test", "genres"]),
    ("살펴볼 곳: 저장할 때 말하지 않음", "mcp.rs", 'if engine["look_here"].as_array().is_some_and(|x| !x.is_empty()) {', 'if engine["look_there"].as_array().is_some_and(|x| !x.is_empty()) {', MCP),
    ("견주기: 죽은 원소의 옛 값도 다르다고 함", "watch.rs", "x[p] == y[q] && (x[p] == 0 || x[p..p + s] == y[q..q + s])", "x[p] == y[q] && x[p..p + s] == y[q..q + s]", LIB),
    ("울타리: 링크를 따라간 곳을 보지 않음", "fence.rs", "p.starts_with(&self.root)", "p.exists()", SAFE),
    ("울타리: 제자리에 바로 씀", "fence.rs", "let made = fs::OpenOptions::new().write(true).create_new(true).open(&tmp).and_then(|mut f| f.write_all(bytes)).and_then(|_| fs::rename(&tmp, to));", "let made = fs::write(to, bytes);", SAFE),
    ("울타리: 장치 이름을 받음", "fence.rs", "    } else if device(s) {", "    } else if false && device(s) {", SAFE),
    ("MCP: 모르는 판을 받음", "mcp.rs", "            Some(v) if *v != MODERN => {", "            Some(v) if *v != MODERN && v.is_null() => {", MCP),
]

want = sys.argv[1:]
jobs = [("(결함 없음)", "session.rs", "", "", LIB), ("(결함 없음: 보안)", "session.rs", "", "", SAFE), ("(결함 없음: MCP)", "session.rs", "", "", MCP)]
jobs += [p for p in PLANTS if not want or any(x in p[0] for x in want)]


def side(k):
    """사본 하나에서 차례로. 도는 동안 원본이 바뀌어도 흔들리지 않게 처음의 사본을 쓴다"""
    at = f"{work}-{k}"
    for d in ["src", "assets", "template", "skill", "docs", "examples", "genres", "tests", "benches"]:
        shutil.copytree(os.path.join(src, d), os.path.join(at, d), dirs_exist_ok=True)
    for f in ["Cargo.toml", "Cargo.lock", "THIRD_PARTY_NOTICES.md"]:
        shutil.copy(os.path.join(src, f), at)
    caught = 0
    for name, file, a, b, suite in jobs[k::SIDES]:
        path = os.path.join(at, "src", file)
        base = open(path, encoding="utf-8").read()
        if a and base.count(a) != 1:
            print("자리를 못 찾음:", name, base.count(a), flush=True)
            continue
        open(path, "w", encoding="utf-8", newline="\n").write(base.replace(a, b) if a else base)
        t = time.time()
        r = subprocess.run(["cargo", "test", "--release", *suite], cwd=at, capture_output=True)
        out = (r.stdout + r.stderr).decode("utf-8", "replace")
        open(path, "w", encoding="utf-8", newline="\n").write(base)
        if "test result:" not in out:
            print("시험이 돌지 않음:", name, out[-900:], flush=True)
            continue
        failed = [l.split("test ")[1].split()[0] for l in out.splitlines() if l.startswith("test ") and l.endswith("FAILED")]
        caught += bool(failed) and bool(a)
        print("기준" if not a else "잡음" if failed else "놓침", name, "|", ", ".join(f.split("::")[-1] for f in failed[:3]), f"| {time.time() - t:.0f}초", flush=True)
    return caught


with ThreadPoolExecutor(SIDES) as pool:
    caught = sum(pool.map(side, range(SIDES)))
print(f"{len(jobs) - 3}종 중 {caught}종 잡음")
