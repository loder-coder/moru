# 보이는 것과 들리는 것을 만드는 코드(정렬, 카메라, 타일, 애니메이션, 섞기, 소리)에 결함을 심고 시험이 잡는지 본다.
# 보는 시험은 tests/render.rs, tests/tiles.rs(이음·도는 타일·흩뿌림), tests/sound.rs 와 src/sound.rs(소리·음량)이다.
# 이름이 _pinned 로 끝나는 시험은 파형의 해시만 본다. 그것으로만 잡히면 "해시만" 이라고 적는다: 무엇이 틀렸는지 말해 주는 시험이 없다는 뜻이다.
# "증명:" 은 엔진이 풀어 쓴 문장을 증명기가 빠뜨리는 결함이고, src/tests.rs 의 무작위 프로그램 시험이 잡아야 한다.
#
#   python tools/plant_render.py            프로젝트 폴더에서. 3분 안쪽
#   python tools/plant_render.py 카메라      이름에 그 말이 들어간 것만
#
# 결함을 하나씩 심고 다시 컴파일하는 대신, 모두 스위치로 넣어 한 번만 빌드하고 MORU_PLANT 로 하나씩 켠다.
# 원본은 건드리지 않고 target/plant_render 의 사본에서만 작업한다.
import ctypes, json, os, shutil, subprocess, sys, time
from concurrent.futures import ThreadPoolExecutor

sys.stdout.reconfigure(encoding="utf-8")
src = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
work = os.path.join(src, "target", "plant_render")
SCENE, VIS, CODE, CHECK, SESSION, IR, VC, DRAW, SOUND, HEAR = "src/scene.rs", "src/check/visual.rs", "src/code.rs", "src/check.rs", "src/session.rs", "src/ir.rs", "src/vc.rs", "src/render.rs", "src/sound.rs", "src/check/audible.rs"
VOICE, SPACE, REEL, VM, PLAY, MAIN = "src/sound/voice.rs", "src/sound/space.rs", "src/sound/audition.rs", "src/vm.rs", "src/play.rs", "src/main.rs"

# 이름, 파일, 자리(하나뿐이어야 한다), 자리 안에서 바꿀 식, 틀린 식
PLANTS = [
    ("정렬: 층을 잊음", SCENE, "(layer as u128) << 96", "(layer as u128) << 96", "0"),
    ("정렬: 음수 깊이가 맨 위로", SCENE, "((depth as u64 ^ 1 << 63) as u128)", "(depth as u64 ^ 1 << 63)", "(depth as u64)"),
    ("정렬: 같은 깊이의 순서가 거꾸로", SCENE, "self.keys.push(key(pen.layer, depth, self.queue.len()));", "depth, self.queue.len()", None),
    ("정렬: 적은 깊이를 카메라만큼 옮김", SCENE, "pen.depth.unwrap_or(foot)", "pen.depth.unwrap_or(foot)", "pen.depth.map(|d| d.saturating_sub(pen.from[1])).unwrap_or(foot)"),
    ("정렬: 기본 깊이가 위쪽 끝", SCENE, "span(d, &a, text, sprites)[3] } else", "span(d, &a, text, sprites)[3]", "span(d, &a, text, sprites)[1]"),
    ("보이는 것: 왼쪽 끝에 한 점 걸친 것을 버림", SCENE, "x1 <= l ||", "x1 <= l", "x1 <= l + 1"),
    ("보이는 것: 아래 끝에 한 점 걸친 것을 버림", SCENE, "y0 >= b ||", "y0 >= b", "y0 >= b - 1"),
    ("카메라: 창 밖에도 그림", SCENE, "[l.max(x), t.max(y), r.min(x + w), b.min(y + h)]", "[l.max(x), t.max(y), r.min(x + w), b.min(y + h)]", "[l, t, r, b]"),
    ("카메라: 창의 자리를 잊음", SCENE, "[v[0].saturating_sub(x), v[1].saturating_sub(y)]", "[v[0].saturating_sub(x), v[1].saturating_sub(y)]", "v"),
    ("타일: 오른쪽 끝의 칸을 빠뜨림", SCENE, "(hi - from - 1).div_euclid(step)", "(hi - from - 1).div_euclid(step)", "(hi - from - 1).div_euclid(step) - 1"),
    ("타일: 왼쪽 끝의 칸을 빠뜨림", SCENE, "(lo - from).div_euclid(step) + 1", "(lo - from).div_euclid(step) + 1", "(lo - from).div_euclid(step) + 2"),
    ("타일: 칸보다 큰 그림을 잊음", CODE, "[o.reach[0].min(x), o.reach[1].min(y), o.reach[2].max(x + s.w), b]", "[o.reach[0].min(x), o.reach[1].min(y), o.reach[2].max(x + s.w), b]", "o.reach"),
    ("타일: 번갈기를 가로로만", IR, "(x + y) as usize % self.pics.len()", "(x + y) as usize", "x as usize"),
    ("타일: 그림을 칸의 왼쪽에 맞춤", IR, "(r - l - w).div_euclid(2)", "(r - l - w).div_euclid(2)", "0"),
    ("타일: 그림을 칸의 위에 맞춤", IR, "b - h]", "b - h", "0 * b"),
    ("타일: 깊이가 칸의 위쪽", SCENE, "corner[1].saturating_add(l.right[1].max(l.down[1]))", "corner[1].saturating_add(l.right[1].max(l.down[1]))", "corner[1]"),
    ("타일: 바뀌는 판에서 음수 값을 놓침", CODE, "usize::try_from(id(i) - lo)", "id(i) - lo", "id(i)"),
    ("타일: 막힘이 마지막 점을 안 봄", VIS, ".chain([n - 1]).collect::<BTreeSet<i64>>()", "n - 1", "0"),
    ("타일: 맵의 오른쪽 밖을 한 점 늦게 앎", VIS, "num(d.w * tw - size[0], loc)", "d.w * tw - size[0]", "d.w * tw - size[0] + 1"),
    ("타일: 맵의 위쪽 밖을 모름", VIS, "op(Op::Lt, y.clone(), num(0, loc))", "num(0, loc)", "num(-1, loc)"),
    ("카메라: 시차의 분자와 분모가 바뀜", VIS, "op(Op::Div, op(Op::Mul, at, num(*a, loc)), num(*b, loc))", "op(Op::Div, op(Op::Mul, at, num(*a, loc)), num(*b, loc))", "op(Op::Div, op(Op::Mul, at, num(*b, loc)), num((*a).max(1), loc))"),
    ("카메라: 작은 세계를 왼쪽 위에 붙임", VIS, "op(Op::Add, lo, op(Op::Div, spare, num(2, loc)))", "num(2, loc)", "num(1 << 30, loc)"),
    ("카메라: 봐주는 네모가 두 배", VIS, "let half = op(Op::Div, each(v, axis), num(2, loc));", "num(2, loc)", "num(1, loc)"),
    ("카메라: 부드럽게 가다 못 미쳐 섬", VIS, "num(ease[axis] - 1, loc)", "ease[axis] - 1", "0"),
    ("카메라: 왼쪽으로는 빠르기 제한이 없음", VIS, "step = clamp(step, op(Op::Sub, num(0, loc), most.clone()), most);", "op(Op::Sub, num(0, loc), most.clone())", "num(-FAR, loc)"),
    ("카메라: snap 을 무시", VIS, "Some(v) => when(v[0].clone(), there, go),", "v[0].clone()", "lit(0, Kind::Bool, loc)"),
    ("카메라: 세계의 끝을 무시", VIS, "let inside = clamp(e, lo.clone(), op(Op::Add, lo.clone(), spare.clone()));", "lo.clone(), op", None),
    ("카메라: 흔들림의 크기가 안 줄어듦", VIS, "clamp(v[0].clone(), num(0, loc), num(SHAKE, loc))", "v[0].clone()", "num(9, loc)"),
    ("카메라: 흔들리지 않음", VIS, "op(Op::Add, state(axis), state(2 + axis))", "op(Op::Add, state(axis), state(2 + axis))", "state(axis)"),
    ("카메라: 값을 바꿔 넣은 뒤 자리를 안 잡음", SESSION, "!set.is_empty() && broken.is_none()", "!set.is_empty()", "false"),
    ("카메라: 게임보다 먼저 움직임", CHECK, "self.p.systems.extend(follow);", "extend(follow)", None),
    ("재생: 장마다 한 틱 더 머무름", VIS, "branch(op(Op::Lt, t, len), stay, vec![turn])", "Op::Lt", "Op::Le"),
    ("재생: 돌아온 것을 다음 장으로 알림", VIS, "h.set(FRAME, zero.clone(), loc), news(num(2, loc))]", "num(2, loc)", "num(1, loc)"),
    ("재생: 끝났다고 틱마다 알림", VIS, "let end = vec![news(over(num(3, loc)))];", "over(num(3, loc))", "num(3, loc)"),
    ("재생: 같은 클립도 처음부터", VIS, "S::If(op(Op::Ne, now, v), then, vec![])", "op(Op::Ne, now, v)", "op(Op::Or, op(Op::Ne, now, v), lit(1, Kind::Bool, loc))"),
    ("재생: 바꿀 때 시계를 안 돌려놓음", VIS, "[FRAME, CLOCK, NEWS].map(", "[FRAME, CLOCK, NEWS]", "[FRAME, FRAME, NEWS]"),
    ("재생: 바꿀 때 소식을 안 지움", VIS, "|n| h.set(n, num(0, loc), loc)", "num(0, loc)", "(if n == NEWS { h.get(NEWS, loc) } else { num(0, loc) })"),
    ("재생: 멈춰도 장이 넘어감", VIS, "branch(c.clone(), vec![go]", "c.clone()", "lit(1, Kind::Bool, loc)"),
    ("재생: 빠르기의 나머지를 버림", VIS, "clamp(op(Op::Sub, t.clone(), len.clone()), zero.clone(), step)", "clamp(op(Op::Sub, t.clone(), len.clone()), zero.clone(), step)", "zero.clone()"),
    ("재생: 뒤집힌 클립을 안 뒤집음", VIS, "map(|n| n ^ 1)", "n ^ 1", "*n"),
    ("재생: 장마다의 틱을 첫 장으로 통일", VIS, "v[k.min(v.len() - 1)].clamp(1, LONG)", "k.min(v.len() - 1)", "0"),
    ("재생: 태어날 때 둘째 장부터", CHECK, "vals.push(lit(fresh(name), ty.kind, loc));", "fresh(name)", '((name.ends_with(".frame") && ty.hi > 0) as i64)'),
    ("재생: system 들보다 나중에 넘어감", CHECK, "self.p.systems.splice(0..0, play);", "splice(0..0, play)", None),
    ("효과: 반짝임이 한 틱 더 감", VIS, "let on = op(Op::Gt, h.get(self.spot(\"flash\"), loc), num(0, loc));", "Op::Gt", "Op::Ge"),
    ("효과: 깜빡임이 반짝임을 가림", VIS, "            if u.flash {\n                // 맞는", "u.flash", "false"),
    ("효과: 색을 안 바꿈", VIS, "clamp(color, num(0, loc), num(0xffffff, loc))", "color", "num(0xff0000, loc)"),
    ("효과: flash 묶음이 조건을 안 봄", SCENE, "Scope::Flash if v[1] != 0", "v[1] != 0", "true"),
    ("효과: 깜빡임이 끝나도 숨음", VIS, "num(8, loc)), num(4, loc))", "num(4, loc)", "num(0, loc)"),
    ("보고: 엔진의 칸이 상태에 섞임", IR, '!made(name) || name.ends_with(".frame")', '!made(name) || name.ends_with(".frame")', "true"),
    ("그림: 위가 잘린 그림이 첫 줄부터 나옴", DRAW, "rows: (y0 - y) as usize..(y1 - y) as usize", "(y0 - y) as usize..(y1 - y) as usize", "0..(y1 - y0) as usize"),
    ("그림: 뒤집힌 그림의 반대쪽이 잘림", DRAW, "(x + s.w - x1, x + s.w - x0)", "(x + s.w - x1, x + s.w - x0)", "(x0 - x, x1 - x)"),
    ("섞기: 반올림을 안 함", DRAW, "let v = v + 0x0080_0080;", "v + 0x0080_0080", "v"),
    ("섞기: 더하기가 255 를 넘음", DRAW, "(v | ((v >> 8 & 0x0001_0001) * 255)) & 0x00ff_00ff", "(v | ((v >> 8 & 0x0001_0001) * 255))", "v"),
    ("섞기: 점마다의 투명도를 안 봄", DRAW, "div255((255 - (p >> 24)) * alpha)", "(255 - (p >> 24))", "((p != u32::MAX) as u32 * 255)"),
    ("섞기: 그림에는 세기가 안 들음", DRAW, " * alpha);", "alpha", "255"),
    ("섞기: 비치는 그림을 그냥 옮김", DRAW, "(Blend::Alpha, None) if !s.soft &&", "!s.soft", "true"),
    ("섞기: 뒤집힌 한 색 그림이 세기를 잃음", DRAW, "(Blend::Alpha, Some(c)) => each(px, s, see, flip, move |d, p| over(d, c, part(p)))", "part(p)", "(if flip { 255 } else { part(p) })"),
    ("섞기: 틀의 모서리를 두 번 칠함", DRAW, "self.rect(x, y + 1, 1, h - 2, c);", "h - 2", "h - 1"),
    ("섞기: 안쪽 세기가 바깥을 잊음", SCENE, "dim(p.style.alpha, ((v[0]", "p.style.alpha", "255"),
    ("섞기: 방식을 안 바꿈", SCENE, "p.style.blend = b;", "b", None),
    ("섞기: 비치는 것이 아래를 덮은 것으로 봄", DRAW, "a == 255 && self.style.blend == Blend::Alpha", "a == 255", "true"),
    ("섞기: 더하는 빛이 아래를 덮은 것으로 봄", DRAW, "self.style.blend == Blend::Alpha && self.px[i] == 0", "self.style.blend == Blend::Alpha", "true"),
    ("섞기: 세기의 범위를 증명하지 않음", VIS, "out.push(St { k: S::Let(slot, ty, v), loc: x.loc });", "ty", "None"),
    ("이음: 모서리를 언제나 봄", IR, "m & sides == sides && on(k)", "m & sides == sides", "true"),
    ("이음: 맵의 끝이 거꾸로", IR, "return !self.bounded;", "!self.bounded", "self.bounded"),
    ("이음: 함께 이어지는 칸을 잊음", VIS, "ids.iter().copied().chain(self.cells(with, kind)).map(|k| k.0).collect();", "with", None),
    ("이음: 동과 서가 바뀜", VIS, "on(if east { 1 } else { 3 })", "if east { 1 } else { 3 }", "if east { 3 } else { 1 }"),
    ("이음: 세로와 가로가 바뀜", VIS, "            (false, true) => 1,\n            (true, false) => 2,", "1", "2"),
    ("이음: 안쪽 모서리를 안 그림", VIS, "corners && side && end && !on(corner)", "!on(corner)", "false"),
    ("이음: 열여섯 장의 차례가 거꾸로", VIS, "return at(m);", "m", "15 - m"),
    ("이음: 마름모 칸을 네모로 나눔", VIS, "let south = (right[0] * d[1] - right[1] * d[0]) * turn.signum() >= 0;", "right[1] * d[0]", "0 * d[0]"),
    ("도는 타일: 장 대신 시계를 봄", CODE, "at: STATE + f.state as u32 + 1,", "f.state as u32 + 1", "f.state as u32 + 2"),
    ("도는 타일: 뒤집힌 클립을 안 뒤집음", SCENE, "image((n >> 1) as usize, n & 1)", "n & 1", "0"),
    ("도는 타일: 끝나는 클립을 받아들임", VIS, "if self.p.arrays[d.once].init[clip] == 1 {", "self.p.arrays[d.once].init[clip] == 1", "false"),
    ("흩뿌림: 세로를 안 봄", IR, "for n in [x, y] {", "[x, y]", "[x, x]"),
    ("흩뿌림: 씨앗을 안 봄", IR, "let mut v = seed as u64;", "seed as u64", "7"),
    ("소리: 같은 소리가 끝없이 겹침", SOUND, "if same >= SAME {", "same >= SAME", "false"),
    ("소리: 더 중요한 소리를 뺏음", SOUND, "if self.rank[p.of as usize].1 > mine {", "self.rank[p.of as usize].1 > mine", "false"),
    ("소리: 효과음이 음악의 음량을 따름", SOUND, "[all * effects * GLIDE, all * music * GLIDE]", "effects", "music"),
    ("소리: 음악이 전체 음량을 안 따름", SOUND, "all * music * GLIDE]", "all", "100"),
    ("소리: 음량이 바뀌면 음악이 처음부터", SOUND, "if tune != self.tune {", "tune != self.tune", "tune != self.tune || self.gain.is_some_and(|g| g[1].0 != g[1].1)"),
    ("소리: 크게 겹치면 넘침", SOUND, "let over = v.abs() - KNEE;", "v.abs() - KNEE", "0"),
    ("소리: 끝을 조용하게 하지 않음", SOUND, "let down = if i < flat { 1.0 }", "i < flat", "true"),
    ("소리: 네모파의 폭을 안 봄", SOUND, "            if p < duty {", "p < duty", "p < 0.5"),
    ("소리: 높은 소리를 안 깎음", SOUND, "filter(&mut raw, s.low_pass, s.high_pass);", "s.low_pass", "0"),
    ("소리: 두 번째 음으로 뛰지 않음", SOUND, "if s.jump != 0 && i >= at(s.jump_at) {", "s.jump != 0", "false"),
    ("소리: 장치가 없으면 음악이 멈춰 있음", SOUND, "map_or(0, |w| (p.at + n) % w.len());", "(p.at + n) % w.len()", "p.at"),
    ("음량: 바뀐 상태를 안 따라감", CHECK, "self.p.systems.extend(loudness);", "extend(loudness)", None),
    ("음량: 저장된 값으로 켜면 처음에 틀림", HEAR, "        self.p.start.stmts.push(set);", "push(set)", None),
    ("음량: 길이를 바꿔도 때가 그대로", HEAR, "*slot = was * ms / b.ms;", "was * ms / b.ms", "was"),
    ("소리: 층이 제 때를 안 기다림", SOUND, "let from = span(t.at).min(n) as usize;", "span(t.at)", "0"),
    ("소리: 층이 바탕의 처음 높이부터 따라감", VOICE, "height(base, base.freq << 16, start + i, whole)", "start + i", "i"),
    ("소리: 층의 pitch 를 안 봄", VOICE, ", whole) * t.pitch / 100 }", "t.pitch", "100"),
    ("소리: 층의 크기를 안 봄", VOICE, "let full = ONE * t.volume.max(0) / 100;", "t.volume.max(0)", "100"),
    ("소리: 층이 바탕의 파형을 안 따름", VOICE, "if t.wave == Wave::Same { base.wave }", "base.wave", "Wave::Square"),
    ("소리: 층의 때가 소리의 길이를 안 따름", SOUND, "if t.of > 0 && v > 0 {", "t.of > 0", "false"),
    ("소리: 겹쳐 커진 곳을 그대로 둠", SOUND, "*v = v.map(|x| voice::mul(x, gain));", "gain", "ONE"),
    ("소리: 적은 씨앗을 안 봄", VOICE, "if t.seed > 0 { t.seed as u32 }", "t.seed > 0", "false"),
    ("소리: 층마다 같은 잡음", VOICE, "else { nth as u32 + 1 };", "nth as u32 + 1", "1"),
    ("소리: level 로 안 내려감", VOICE, "let decay = if level < ONE {", "level < ONE", "false"),
    ("소리: 줄어드는 모양이 안 굽음", VOICE, "n - flat, t.curve))", "t.curve", "1"),
    ("소리: 갑자기 시작함", VOICE, "let rise = span(t.attack).max(RISE).min(n);", "span(t.attack).max(RISE)", "span(t.attack).max(1)"),
    ("소리: 층의 끝을 조용하게 하지 않음", VOICE, "span(t.sustain)).min(n - EDGE)", "n - EDGE", "n"),
    ("소리: 높이가 정한 때에 안 멈춤", VOICE, "let over = if t.slide_ms > 0 {", "t.slide_ms > 0", "false"),
    ("소리: 높이가 안 굽음", VOICE, "(ONE - fall(i, over, t.slide_curve)) / 256;", "t.slide_curve", "1"),
    ("소리: 거르개가 안 미끄러짐", VOICE, "(t.low_pass + mul(t.sweep, ONE - fall(i, n, t.curve)))", "mul(t.sweep, ONE - fall(i, n, t.curve))", "0"),
    ("소리: 거르개를 안 세움", VOICE, "let k = (1414 - 13 * resonance.min(100)) * ONE / 1000;", "resonance.min(100)", "0"),
    ("소리: 한쪽으로 치우침", VOICE, "* (2 * duty - 100),", "(2 * duty - 100)", "0"),
    ("소리: 알갱이로 안 나눔", VOICE, "        if t.grain > 0 {", "t.grain > 0", "false"),
    ("소리: 잡음을 안 섞음", VOICE, "v = (v * (100 - t.noise) + mean * t.noise) / 100;", "(v * (100 - t.noise) + mean * t.noise) / 100", "v"),
    ("소리: 전체에 건 attack 을 잊음", VOICE, "let rise = span(w.attack);", "span(w.attack)", "0"),
    ("소리: 층 있는 preset 을 어둡게 하면 바탕만 어두움", HEAR, 'if given("low_pass") && s.low_pass > 0 &&', "s.low_pass > 0", "false"),
    ("소리: reverb 만 적으면 안 울림", HEAR, "            s.wet = WET;", "WET", "0"),
    ("자리: 왼쪽과 오른쪽이 바뀜", SOUND, "*o = [press(mid - side), press(mid + side)];", "[press(mid - side), press(mid + side)]", "[press(mid + side), press(mid - side)]"),
    ("자리: 스피커가 하나이면 한쪽만 들림", SOUND, "*o = press(self.loud(s)[0]);", "self.loud(s)[0]", "{ let [mid, side] = self.loud(s); mid + side }"),
    ("자리: 층의 pan 을 안 봄", SOUND, "o[1] + v * t.pan / 100]", "t.pan", "0"),
    ("자리: 소리의 pan 이 층에 안 더해짐", SOUND, "let pan = (t.pan + s.pan).clamp(-100, 100);", "(t.pan + s.pan)", "t.pan"),
    ("자리: 옛 열쇠만 쓴 소리의 pan 을 안 봄", SOUND, "(*v as i64 * s.pan / 100) as i16", "s.pan", "0"),
    ("자리: 틀 때 적은 pan 을 안 봄", SOUND, "(side * (100 - p.pan.abs()) + v * p.pan) / 100", "v * p.pan", "0"),
    ("자리: 하나로 친 소리들의 첫 자리만 봄", SOUND, "self.start(*n, sum / count);", "sum / count", "{ let _ = (sum, count); at(i) }"),
    ("자리: 사라지는 소리의 좌우는 안 사라짐", SOUND, "map_or(0, |v| *v as i64 * k / FADE);", "*v as i64 * k / FADE", "*v as i64"),
    ("자리: 게임이 적은 pan 을 안 넘김", VM, "self.pans.push(at);", "at", "0"),
    ("자리: 지난 틱의 pan 이 남음", VM, "        self.pans.clear();", "clear", None),
    ("자리: pan 의 범위를 증명하지 않음", HEAR, "St { k: S::Let(slot, ty, v), loc }", "ty", "None"),
    ("되울림: 동굴이 방과 같음", SPACE, "Space::Cave => &CAVE,", "&CAVE", "&ROOM"),
    ("되울림: wet 을 안 봄", SOUND, "to[i] += v * *k / 100;", "*k", "100"),
    ("되울림: 안 멎음", SPACE, "self.left.saturating_sub(1)", "self.left.saturating_sub(1)", "self.left"),
    ("되울림: 웅웅거림", SPACE, "* LOW_CUT / UNIT]", "LOW_CUT", "UNIT"),
    ("되울림: 높은 소리가 안 사라짐", SPACE, "(l.old() * self.plan.bright + *d * (UNIT - self.plan.bright)) / UNIT", "self.plan.bright", "UNIT"),
    ("되울림: 소리마다 곳을 새로 둠", SOUND, "if !places.iter().any(|p| p.0 == reverb) {", "places.iter().any(|p| p.0 == reverb)", "false"),
    ("되울림: 소리를 못 내는 동안 멈춤", SOUND, "while n > 0 && (", "n > 0", "false"),
    ("되울림: 다 울리기 전에 끝났다고 봄", SOUND, "self.on.is_empty() && !self.places.iter().any(|p| p.1.busy())", "self.places.iter().any(|p| p.1.busy())", "false"),
    ("장치: 좌우 장치에 한 줄로 섞은 것을 넣음", PLAY, "                    if wide {\n                        lock(mixer).wide(out);", "wide", "false"),
    ("장치: 좌우를 따로 세어 두 배 빠르다고 함", PLAY, "if wide { 2 } else { 1 }", "wide", "false"),
    ("듣기: 안내의 시각이 1초 늦음", REEL, "        self.0.extend(sound);\n        at\n", "        at\n", None),
    ("듣기: 옛것과 새것이 바뀜", REEL, "[&CLASSIC[i].1, &PRESETS[i].1].map(listen)", "[&CLASSIC[i].1, &PRESETS[i].1]", "[&PRESETS[i].1, &CLASSIC[i].1]"),
    ("듣기: 사람이 적은 안내를 덮어씀", MAIN, "std::fs::read(&file).is_ok_and(|b| b != data)", "std::fs::read(&file).is_ok_and(|b| b != data)", "false"),
    ("듣기: 좌우가 있는 소리를 한 줄로 저장", MAIN, "wide(&s.shape).unwrap_or_else(", "wide(&s.shape)", "None"),
    ("증명: 반복 안의 묶음이 바꾼 것을 잊음", VC, "S::Scope(_, _, body) => self.mods(body, locals, m, inner),", "S::Scope", None),
    ("증명: 묶음 안의 문장을 건너뜀", VC, "                self.block(w, body);\n            }\n", "self.block", None),
]
SPECIAL = {
    "섞기: 방식을 안 바꿈": ("p.style.blend = b;", "if !crate::plant(N) { p.style.blend = b; }"),
    "이음: 함께 이어지는 칸을 잊음": ("ids.iter().copied().chain(self.cells(with, kind)).map(|k| k.0).collect();", "ids.iter().copied().chain(self.cells(with, kind)).map(|k| k.0).take(if crate::plant(N) { ids.len() } else { usize::MAX }).collect();"),
    "음량: 바뀐 상태를 안 따라감": ("self.p.systems.extend(loudness);", "if !crate::plant(N) { self.p.systems.extend(loudness); }"),
    "음량: 저장된 값으로 켜면 처음에 틀림": ("        self.p.start.stmts.push(set);", "        if !crate::plant(N) { self.p.start.stmts.push(set); }"),
    "자리: 지난 틱의 pan 이 남음": ("        self.pans.clear();", "        if !crate::plant(N) { self.pans.clear(); }"),
    "듣기: 안내의 시각이 1초 늦음": ("        self.0.extend(sound);\n        at\n", "        self.0.extend(sound);\n        at + crate::plant(N) as i64\n"),
    "증명: 반복 안의 묶음이 바꾼 것을 잊음": ("| S::Scope(_, _, body) => self.mods(body, locals, m, inner),", "=> self.mods(body, locals, m, inner), S::Scope(..) if crate::plant(N) => {} S::Scope(_, _, body) => self.mods(body, locals, m, inner),"),
    "증명: 묶음 안의 문장을 건너뜀": ("                for e in es {\n                    self.ev(w, e);\n                }\n                self.block(w, body);", "                for e in es {\n                    self.ev(w, e);\n                }\n                if !crate::plant(N) { self.block(w, body); }"),
    "정렬: 같은 깊이의 순서가 거꾸로": ("self.keys.push(key(pen.layer, depth, self.queue.len()));", "self.keys.push(key(pen.layer, if crate::plant(N) { depth * 1024 - self.queue.len() as i64 } else { depth }, self.queue.len()));"),
    "카메라: 세계의 끝을 무시": ("let inside = clamp(e, lo.clone(), op(Op::Add, lo.clone(), spare.clone()));", "let inside = if crate::plant(N) { e } else { clamp(e, lo.clone(), op(Op::Add, lo.clone(), spare.clone())) };"),
    "카메라: 게임보다 먼저 움직임": ("self.p.systems.extend(follow);", "if crate::plant(N) { self.p.systems.splice(0..0, follow); } else { self.p.systems.extend(follow); }"),
    "재생: system 들보다 나중에 넘어감": ("self.p.systems.splice(0..0, play);", "if crate::plant(N) { self.p.systems.extend(play); } else { self.p.systems.splice(0..0, play); }"),
}

for d in ["src", "assets", "template", "skill", "docs", "examples", "genres", "tests", "benches"]:
    shutil.copytree(os.path.join(src, d), os.path.join(work, d), dirs_exist_ok=True)
for f in ["Cargo.toml", "Cargo.lock", "THIRD_PARTY_NOTICES.md"]:
    shutil.copy(os.path.join(src, f), work)
texts = {}
lost = []
for i, (name, file, at, a, b) in enumerate(PLANTS, 1):
    if file not in texts:
        texts[file] = open(os.path.join(work, file), encoding="utf-8").read()
    if name in SPECIAL:
        at, new = SPECIAL[name][0], SPECIAL[name][1].replace("N", str(i), 1)
    else:
        new = at.replace(a, f"(if crate::plant({i}) {{ {b} }} else {{ {a} }})", 1)
    if texts[file].count(at) != 1:
        lost.append(f"{name} ({texts[file].count(at)}곳)")
        continue
    texts[file] = texts[file].replace(at, new.replace("crate::plant", "moru::plant") if file == MAIN else new)
if lost:
    sys.exit("자리를 못 찾음: " + ", ".join(lost))
for f, s in texts.items():
    open(os.path.join(work, f), "w", encoding="utf-8", newline="\n").write(s)
with open(os.path.join(work, "src/lib.rs"), "a", encoding="utf-8", newline="\n") as f:
    f.write('\npub fn plant(n: usize) -> bool {\n    static ON: std::sync::OnceLock<usize> = std::sync::OnceLock::new();\n    *ON.get_or_init(|| std::env::var("MORU_PLANT").ok().and_then(|v| v.parse().ok()).unwrap_or(0)) == n\n}\n')

t = time.time()
r = subprocess.run(["cargo", "test", "--release", "--lib", "--test", "render", "--test", "tiles", "--test", "sound", "--no-run", "--message-format=json"], cwd=work, capture_output=True)
exe = {m["target"]["name"]: m["executable"] for m in map(json.loads, r.stdout.decode("utf-8").splitlines()) if m.get("executable") and m["profile"]["test"]}  # 시험이 아닌 moru.exe 는 뺀다
if len(exe) != 4:
    msgs = [m["message"]["rendered"] for m in map(json.loads, r.stdout.decode("utf-8").splitlines()) if m.get("reason") == "compiler-message" and m["message"]["level"] == "error"]
    sys.exit("컴파일 실패\n" + "\n".join(msgs)[:3000])
print(f"빌드 {time.time() - t:.0f}초", flush=True)


def fence(size):
    """시험 하나가 쓸 수 있는 메모리를 정하고, 이 도구가 멈추면 띄운 시험도 함께 끝나게 한다 (Windows 의 job).
    끝나지 않는 되풀이를 만드는 결함이 컴퓨터의 메모리를 다 쓴 일이 있다."""
    if os.name != "nt":
        return
    k = ctypes.WinDLL("kernel32", use_last_error=True)
    k.CreateJobObjectW.restype = k.GetCurrentProcess.restype = ctypes.c_void_p
    limits = (ctypes.c_uint64 * 18)()  # JOBOBJECT_EXTENDED_LIMIT_INFORMATION (64비트)
    limits[2], limits[14] = 0x100 | 0x2000, size  # PROCESS_MEMORY | KILL_ON_JOB_CLOSE, ProcessMemoryLimit
    job = ctypes.c_void_p(k.CreateJobObjectW(None, None))
    if not (k.SetInformationJobObject(job, 9, limits, ctypes.sizeof(limits)) and k.AssignProcessToJobObject(job, ctypes.c_void_p(k.GetCurrentProcess()))):
        sys.exit(f"메모리 한도를 걸지 못함 ({ctypes.get_last_error()})")


fence(2 << 30)


def run(i):
    name = PLANTS[i - 1][0].split(":")[0] if i else ""
    render, tiles, sound, tones = [[exe[k], *only, "--test-threads=3"] for k, *only in (["render"], ["tiles"], ["sound"], ["moru", "sound::"])]
    todo = {"증명": [[exe["moru"], "playback_and_cameras"]], "소리": [sound, tones], "자리": [sound, tones], "되울림": [sound, tones], "듣기": [sound, tones], "장치": [[exe["moru"], "play::"]], "음량": [sound], "이음": [tiles], "도는 타일": [tiles], "흩뿌림": [tiles], "": [render, tiles, sound, tones]}.get(name, [render])
    failed = []
    for cmd in todo:
        try:
            r = subprocess.run(cmd, cwd=work, capture_output=True, env={**os.environ, "MORU_PLANT": str(i)}, timeout=120)
        except subprocess.TimeoutExpired:
            failed.append("시간 초과")
            continue
        bad = [l.split()[1] for l in r.stdout.decode("utf-8", "replace").splitlines() if l.startswith("test ") and l.endswith("FAILED")]
        failed += bad or ["시험이 죽음"] * (r.returncode != 0)
    return i, failed


want = sys.argv[1:]
todo = [0] + [i for i, p in enumerate(PLANTS, 1) if not want or any(w in p[0] for w in want)]
caught = 0
with ThreadPoolExecutor(max(2, os.cpu_count() // 4)) as ex:
    for i, failed in ex.map(run, todo):
        caught += bool(failed) and i > 0
        by_hash = bool(failed) and all(f.endswith("_pinned") for f in failed)
        print("기준" if i == 0 else "해시만" if by_hash else "잡음" if failed else "놓침", PLANTS[i - 1][0] if i else "(결함 없음)", "|", ", ".join(failed[:3]) + (f" 외 {len(failed) - 3}" if len(failed) > 3 else ""), flush=True)
print(f"{len(todo) - 1}종 중 {caught}종 잡음 ({time.time() - t:.0f}초)")
