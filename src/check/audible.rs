//! 들리는 것들의 선언: 효과음의 모양과 음량.
//!
//! 음량은 카메라처럼 게임의 상태에서 셈하는 값이다. 엔진이 가진 상태(`mixer.music`)에 있으므로 되감으면 함께 돌아가고,
//! 0~100 을 벗어나지 않는지도 다른 값처럼 증명한다.

use super::*;
use crate::sound::PRESETS;

const KEYS: &str = "preset, wave, freq(Hz), slide(바뀌는 Hz), slide_ms, slide_curve(1~8), ms, volume(0~100), noise(0~100), grain(1초의 알갱이 수), seed, duty(5~95), attack(ms), decay(ms), level(0~100), sustain(ms), curve(1~8), jump(Hz), jump_at(ms), vibrato(Hz), vibrato_rate(1~50), low_pass(Hz), sweep(low_pass 가 바뀌는 Hz), resonance(0~100), high_pass(Hz), pan(-100~100), reverb, wet(0~100), priority(0~9), 겹치는 층은 layer { at: 30, pitch: 200, volume: 40 }";
const WAVES: [(&str, Wave); 5] = [("Square", Wave::Square), ("Triangle", Wave::Triangle), ("Saw", Wave::Saw), ("Sine", Wave::Sine), ("Noise", Wave::Noise)];
const SPACES: [(&str, Space); 5] = [("Dry", Space::Dry), ("Room", Space::Room), ("Hall", Space::Hall), ("Cave", Space::Cave), ("Echo", Space::Echo)];
/// reverb 만 적었을 때의 wet
const WET: i64 = 30;

/// 바탕과 층이 함께 갖는 값의 자리와 범위
fn slot<'t>(t: &'t mut Tone, k: &str) -> Option<(&'t mut i64, i64, i64)> {
    Some(match k {
        "freq" => (&mut t.freq, 20, 8000),
        "slide" => (&mut t.slide, -8000, 8000),
        "slide_ms" => (&mut t.slide_ms, 0, 3000),
        "slide_curve" => (&mut t.slide_curve, 1, 8),
        "ms" => (&mut t.ms, 5, 3000),
        "noise" => (&mut t.noise, 0, 100),
        "grain" => (&mut t.grain, 0, 400),
        "seed" => (&mut t.seed, 0, 65535),
        "duty" => (&mut t.duty, 5, 95),
        "attack" => (&mut t.attack, 0, 3000),
        "decay" => (&mut t.decay, 0, 3000),
        "level" => (&mut t.level, 0, 100),
        "sustain" => (&mut t.sustain, 0, 3000),
        "curve" => (&mut t.curve, 1, 8),
        "jump" => (&mut t.jump, -8000, 8000),
        "jump_at" => (&mut t.jump_at, 0, 3000),
        "vibrato" => (&mut t.vibrato, 0, 2000),
        "vibrato_rate" => (&mut t.vibrato_rate, 1, 50),
        "low_pass" => (&mut t.low_pass, 0, 20000),
        "sweep" => (&mut t.sweep, -20000, 20000),
        "resonance" => (&mut t.resonance, 0, 100),
        "high_pass" => (&mut t.high_pass, 0, 20000),
        "pan" => (&mut t.pan, -100, 100),
        _ => return None,
    })
}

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

    /// `play 소리 pan 식`. 자리를 범위가 있는 이름에 담아, 벗어나지 않는지도 다른 값처럼 증명한다
    pub(super) fn play_at(&mut self, cx: &mut Cx, sound: usize, at: &Ex, loc: Loc) -> St {
        let v = self.want(cx, at, Kind::Int, "pan");
        if let K::Lit(n) = v.k {
            if !(-100..=100).contains(&n) {
                self.err("E013", at.loc, "pan 은 왼쪽 -100 에서 오른쪽 100 까지");
            }
            return St { k: S::Play(sound, Some(v)), loc };
        }
        let ty = Some(Ty { kind: Kind::Int, lo: -100, hi: 100 });
        cx.locals.push(Local { name: "pan".into(), ty, pool: None });
        cx.mutable.push(false);
        let slot = cx.locals.len() - 1;
        let play = S::Play(sound, Some(E { k: K::Local(slot), kind: Kind::Int, loc: at.loc }));
        St { k: S::Scope(Scope::Made, vec![], vec![St { k: S::Let(slot, ty, v), loc }, St { k: play, loc }]), loc }
    }

    /// `preset`, `wave` 의 이름 하나를 표에서 고른다
    fn pick<T: Copy>(&mut self, key: &str, e: &Ex, all: &[(&str, T)]) -> Option<T> {
        let found = if let X::Name(n) = &e.k { all.iter().find(|x| x.0 == n).map(|x| x.1) } else { None };
        if found.is_none() {
            self.err("E010", e.loc, format!("그런 {key} 이(가) 없음")).hint = format!("{key}: {}", all.iter().map(|x| x.0).collect::<Vec<_>>().join(", "));
        }
        found
    }

    /// 효과음 하나의 모양. preset 은 어디에 적든 바탕이고, 나머지가 그 위에 덮인다. 층은 preset 의 층에 더해진다
    pub(super) fn shape(&mut self, kv: &[(String, Ex)], layers: &[(Loc, Vec<(String, Ex)>)], loc: Loc) -> Shape {
        let before = self.errs.len();
        let base = kv.iter().find(|x| x.0 == "preset").and_then(|x| self.pick("preset", &x.1, &PRESETS));
        let mut s = base.unwrap_or(Shape::PLAIN);
        let mut t = s.base();
        for (k, e) in kv {
            let at = match k.as_str() {
                "preset" => continue,
                "wave" => {
                    t.wave = self.pick("wave", e, &WAVES).unwrap_or(t.wave);
                    continue;
                }
                "reverb" => {
                    s.reverb = self.pick("reverb", e, &SPACES).unwrap_or(s.reverb);
                    continue;
                }
                "volume" => (&mut s.volume, 0, 100),
                "wet" => (&mut s.wet, 0, 100),
                "priority" => (&mut s.priority, 0, 9),
                _ => match slot(&mut t, k) {
                    Some(at) => at,
                    None => {
                        self.err("E010", e.loc, format!("sound 에 `{k}` 이(가) 없음")).hint = KEYS.into();
                        continue;
                    }
                },
            };
            self.put(k, e, at);
        }
        // preset 의 길이만 바꾸면 그 안의 때도 같은 비율로 늘고 준다. 층의 때는 만들 때 맞춘다
        if let Some(b) = base.filter(|b| b.ms != t.ms) {
            let given = |k: &str| kv.iter().any(|x| x.0 == k);
            let ms = t.ms;
            for (k, slot, was) in [
                ("attack", &mut t.attack, b.attack),
                ("decay", &mut t.decay, b.decay),
                ("sustain", &mut t.sustain, b.sustain),
                ("jump_at", &mut t.jump_at, b.jump_at),
                ("slide_ms", &mut t.slide_ms, b.slide_ms),
            ] {
                if !given(k) {
                    *slot = was * ms / b.ms;
                }
            }
        }
        s = s.with(&t);
        let given = |k: &str| kv.iter().any(|x| x.0 == k);
        if s.reverb == Space::Dry {
            if given("wet") {
                self.err("E013", loc, "wet 는 reverb(되울리는 곳: Room, Hall, Cave, Echo) 가 있어야 뜻이 있음");
            }
            s.wet = 0;
        } else if s.wet == 0 && !given("wet") {
            s.wet = WET;
        }
        if self.errs.len() > before {
            return s;
        }
        self.fits(&t, kv, t.wave, loc);
        // 준비된 소리는 층까지 한 덩어리로 듣는다. 천천히 커지게, 어둡게, 얇게 하면 바탕만이 아니라 전체가 그래야 한다
        if let Some(b) = base.filter(|b| b.layers[0].is_some()) {
            if given("attack") {
                (s.whole.attack, s.attack) = (s.attack, b.attack * s.ms / b.ms);
            }
            if given("low_pass") && s.low_pass > 0 && !given("sweep") && !given("resonance") {
                (s.whole.low_pass, s.low_pass) = (s.low_pass, b.low_pass);
            }
            if given("high_pass") {
                (s.whole.high_pass, s.high_pass) = (s.high_pass, b.high_pass);
            }
        }
        for (l, kv) in layers {
            let Some(t) = self.tone(kv, &s, *l) else { continue };
            match s.layers.iter_mut().find(|x| x.is_none()) {
                Some(room) => *room = Some(t),
                None => drop(self.err("E013", *l, format!("층이 너무 많음: 바탕 말고 {LAYERS}개까지 (preset 의 층도 센다)"))),
            }
        }
        s
    }

    /// 층 하나. 적지 않으면 높이와 파형은 바탕을 따르고, 소리가 끝날 때까지 울린다
    fn tone(&mut self, kv: &[(String, Ex)], s: &Shape, loc: Loc) -> Option<Tone> {
        let before = self.errs.len();
        let given = |k: &str| kv.iter().any(|x| x.0 == k);
        let mut t = Tone::PLAIN;
        for (k, e) in kv {
            let at = match k.as_str() {
                "wave" => {
                    t.wave = self.pick("wave", e, &WAVES).unwrap_or(t.wave);
                    continue;
                }
                "at" => (&mut t.at, 0, 3000),
                "volume" => (&mut t.volume, 0, 200),
                "pitch" => (&mut t.pitch, 10, 1000),
                _ => match slot(&mut t, k) {
                    Some(at) => at,
                    None => {
                        self.err("E010", e.loc, format!("layer 에 `{k}` 이(가) 없음")).hint =
                            format!("층에는 at(시작하는 ms), pitch(바탕 높이의 %), volume(바탕이 100, 0~200) 과 파형을 만드는 값만. preset, reverb, wet, priority 는 소리 전체의 것이다. {KEYS}");
                        continue;
                    }
                },
            };
            self.put(k, e, at);
        }
        if !given("ms") {
            t.ms = (s.ms - t.at).max(1);
        }
        if self.errs.len() > before {
            return None;
        }
        if t.at + t.ms > s.ms || t.at >= s.ms {
            self.err("E013", loc, format!("층이 소리보다 늦게 끝남: at {} + ms {} 이(가) 소리의 ms {} 보다 김", t.at, t.ms, s.ms));
        }
        if given("freq") && given("pitch") {
            self.err("E013", loc, "층의 높이는 freq(제 높이) 와 pitch(바탕 높이의 %) 가운데 하나로 적음");
        }
        self.fits(&t, kv, if t.wave == Wave::Same { s.wave } else { t.wave }, loc);
        (self.errs.len() == before).then_some(t)
    }

    /// 값 하나를 제자리에 넣는다
    fn put(&mut self, k: &str, e: &Ex, (to, lo, hi): (&mut i64, i64, i64)) {
        let v = self.konst(e);
        *to = v.clamp(lo, hi);
        if v < lo || v > hi {
            self.err("E013", e.loc, format!("{k}: {lo}~{hi}"));
        }
    }

    /// 바탕이나 층의 값들이 서로 맞는가
    fn fits(&mut self, t: &Tone, kv: &[(String, Ex)], wave: Wave, loc: Loc) {
        let given = |k: &str| kv.iter().any(|x| x.0 == k);
        if t.attack + t.decay + t.sustain > t.ms {
            let decay = if t.decay > 0 { format!(" + decay {}", t.decay) } else { String::new() };
            self.err("E013", loc, format!("attack {}{decay} + sustain {} 이(가) ms {} 보다 김", t.attack, t.sustain, t.ms)).hint =
                "ms 는 전체 길이다. attack 동안 커지고, decay 동안 level 까지 내려가고, sustain 동안 울리고, 남은 동안 줄어든다".into();
        }
        if t.jump != 0 && t.jump_at >= t.ms {
            self.err("E013", loc, format!("jump_at {} 이(가) ms {} 안에 있지 않음", t.jump_at, t.ms));
        }
        if given("duty") && t.duty != Shape::PLAIN.duty && !matches!(wave, Wave::Square | Wave::Rough) {
            self.err("E013", loc, "duty 는 네모파(Square)에서만 뜻이 있음");
        }
        if t.low_pass == 0 && (given("sweep") || given("resonance")) {
            self.err("E013", loc, "sweep 과 resonance 는 low_pass 가 있어야 뜻이 있음");
        }
        if t.level == 100 && given("decay") {
            self.err("E013", loc, "decay 는 level(내려가서 머무는 크기, %) 과 함께 적어야 뜻이 있음");
        }
    }
}
