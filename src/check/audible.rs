//! 들리는 것들의 선언: 효과음의 모양과 음량.
//!
//! 음량은 카메라처럼 게임의 상태에서 셈하는 값이다. 엔진이 가진 상태(`mixer.music`)에 있으므로 되감으면 함께 돌아가고,
//! 0~100 을 벗어나지 않는지도 다른 값처럼 증명한다.

use super::*;
use crate::sound::PRESETS;

const KEYS: &str = "preset, wave, freq(Hz), slide(끝까지 바뀌는 Hz), ms, volume(0~100), noise(0~100), duty(5~95), attack(ms), sustain(ms), jump(Hz), jump_at(ms), vibrato(Hz), vibrato_rate(1~50), low_pass(Hz), high_pass(Hz), priority(0~9)";
const WAVES: [(&str, Wave); 4] = [("Square", Wave::Square), ("Triangle", Wave::Triangle), ("Saw", Wave::Saw), ("Sine", Wave::Sine)];

/// 음량의 이름. 순서는 엔진이 만든 상태의 순서다
pub(super) const BUSES: [&str; 3] = ["master", "music", "sfx"];

impl Ck<'_> {
    pub(super) fn mixer(&mut self, v: &[(String, Loc, Ex)], loc: Loc) {
        self.declare("mixer", Sym::Mixer, loc);
        if self.p.mixer.is_some() {
            return;
        }
        for (i, (k, l, _)) in v.iter().enumerate() {
            if !BUSES.contains(&k.as_str()) {
                self.err("E010", *l, format!("mixer 에 `{k}` 이(가) 없음")).hint = "master(전체), music(음악), sfx(효과음). 저마다 0~100".into();
            } else if v[..i].iter().any(|x| x.0 == *k) {
                self.err("E011", *l, format!("`{k}` 이(가) 두 번 나옴"));
            }
        }
        self.p.mixer = Some(self.p.states.len());
        for k in BUSES {
            self.p.states.push(StateD { name: format!("mixer.{k}"), ty: Ty { kind: Kind::Int, lo: 0, hi: 100 }, init: 100, saved: false });
        }
    }

    /// 음량을 정하는 system 하나. 켠 직후의 음량을 정하는 일은 카메라처럼 start 의 끝에 붙인다
    pub(super) fn loudness(&mut self, v: &[(String, Loc, Ex)], loc: Loc, start: Option<&mut Cx>) -> Option<SysD> {
        let at = self.p.mixer?;
        let before = self.errs.len();
        let all = |ck: &mut Self, cx: &mut Cx| -> St {
            let set = |(i, k): (usize, &&str)| {
                let (_, l, e) = v.iter().find(|x| x.0 == **k)?;
                let e = ck.want(cx, e, Kind::Int, "음량");
                Some(St { k: S::SetState(at + i, e), loc: *l })
            };
            St { k: S::Scope(Scope::Made, vec![], BUSES.iter().enumerate().filter_map(set).collect()), loc }
        };
        let resume = |locals: &[Local]| Cx { mutable: vec![false; locals.len()], locals: locals.to_vec(), ..Cx::new(Mode::Draw) };
        let mut cx = resume(&self.p.settle.locals);
        let set = all(self, &mut cx);
        self.p.settle.stmts.push(set);
        self.p.settle.locals = cx.locals;
        if self.errs.len() > before {
            return None; // 같은 식을 세 번 읽으므로 오류는 한 번만
        }
        let mut own = resume(&self.p.start.locals);
        let cx = start.unwrap_or(&mut own);
        let set = all(self, cx);
        self.p.start.stmts.push(set);
        self.p.start.locals.clone_from(&cx.locals);
        let mut cx = Cx::new(Mode::Draw);
        let set = all(self, &mut cx);
        Some(SysD { name: "(mixer)".into(), body: Body { locals: cx.locals, stmts: vec![set] }, loc })
    }

    /// `preset`, `wave` 의 이름 하나를 표에서 고른다
    fn pick<T: Copy>(&mut self, key: &str, e: &Ex, all: &[(&str, T)]) -> Option<T> {
        let found = if let X::Name(n) = &e.k { all.iter().find(|x| x.0 == n).map(|x| x.1) } else { None };
        if found.is_none() {
            self.err("E010", e.loc, format!("그런 {key} 이(가) 없음")).hint = format!("{key}: {}", all.iter().map(|x| x.0).collect::<Vec<_>>().join(", "));
        }
        found
    }

    /// 효과음 하나의 모양. preset 은 어디에 적든 바탕이고, 나머지가 그 위에 덮인다
    pub(super) fn shape(&mut self, kv: &[(String, Ex)], loc: Loc) -> Shape {
        let before = self.errs.len();
        let mut s = Shape::PLAIN;
        let base = kv.iter().find(|x| x.0 == "preset").and_then(|x| self.pick("preset", &x.1, &PRESETS));
        if let Some(b) = base {
            s = b;
        }
        for (k, e) in kv {
            let (slot, lo, hi) = match k.as_str() {
                "preset" => continue,
                "wave" => {
                    s.wave = self.pick("wave", e, &WAVES).unwrap_or(s.wave);
                    continue;
                }
                "freq" => (&mut s.freq, 20, 8000),
                "slide" => (&mut s.slide, -8000, 8000),
                "ms" => (&mut s.ms, 5, 3000),
                "volume" => (&mut s.volume, 0, 100),
                "noise" => (&mut s.noise, 0, 100),
                "duty" => (&mut s.duty, 5, 95),
                "attack" => (&mut s.attack, 0, 3000),
                "sustain" => (&mut s.sustain, 0, 3000),
                "jump" => (&mut s.jump, -8000, 8000),
                "jump_at" => (&mut s.jump_at, 0, 3000),
                "vibrato" => (&mut s.vibrato, 0, 2000),
                "vibrato_rate" => (&mut s.vibrato_rate, 1, 50),
                "low_pass" => (&mut s.low_pass, 0, 20000),
                "high_pass" => (&mut s.high_pass, 0, 20000),
                "priority" => (&mut s.priority, 0, 9),
                _ => {
                    self.err("E010", e.loc, format!("sound 에 `{k}` 이(가) 없음")).hint = KEYS.into();
                    continue;
                }
            };
            let v = self.konst(e);
            *slot = v.clamp(lo, hi);
            if v < lo || v > hi {
                self.err("E013", e.loc, format!("{k}: {lo}~{hi}"));
            }
        }
        // preset 의 길이만 바꾸면 그 안의 때도 같은 비율로 늘고 준다
        if let Some(b) = base.filter(|b| b.ms != s.ms) {
            let given = |k: &str| kv.iter().any(|x| x.0 == k);
            for (k, slot, was) in [("attack", &mut s.attack, b.attack), ("sustain", &mut s.sustain, b.sustain), ("jump_at", &mut s.jump_at, b.jump_at)] {
                if !given(k) {
                    *slot = was * s.ms / b.ms;
                }
            }
        }
        if self.errs.len() > before {
            return s;
        }
        if s.attack + s.sustain > s.ms {
            self.err("E013", loc, format!("attack {} + sustain {} 이(가) ms {} 보다 김", s.attack, s.sustain, s.ms)).hint =
                "ms 는 전체 길이다. attack 동안 커지고 sustain 동안 울리고 남은 동안 줄어든다".into();
        }
        if s.jump != 0 && s.jump_at >= s.ms {
            self.err("E013", loc, format!("jump_at {} 이(가) ms {} 안에 있지 않음", s.jump_at, s.ms));
        }
        if s.duty != Shape::PLAIN.duty && kv.iter().any(|x| x.0 == "duty") && !matches!(s.wave, Wave::Square | Wave::Rough) {
            self.err("E013", loc, "duty 는 네모파(Square)에서만 뜻이 있음");
        }
        s
    }
}
