//! 사람이 들을 묶음 (`moru sound --presets -o 폴더`): 준비된 효과음의 옛것과 새것, 맞히기, 울리는 곳과 좌우, 그리고 빈칸이 있는 안내.
//!
//! 소리는 모두 게임에서 음량 100 으로 한 번 튼 그대로이고, 크기를 맞추거나 다듬지 않는다. 잰 수도 함께 적지만
//! 그것으로는 좋은 소리인지 알 수 없다. 판정은 사람이 안내의 빈칸에 적는 것이다.

use super::{listen, measure, wav_wide, CLASSIC, LEAD, PRESETS, RATE};
use crate::ir::{Shape, Space};
use std::fmt::Write;

/// 안내의 이름. 사람이 적어 넣는 파일이라 이미 있으면 덮어쓰지 않는다
pub const GUIDE: &str = "청취 안내.txt";

/// 저마다 노린 것과, 듣고 답할 것
const ASK: [(&str, &str); 10] = [
    ("짧고 밝게 솟고, 그 위에서 높은 두 점이 반짝인다", "주운 것처럼 가볍고 기분 좋은가? 동전과 헷갈리지 않는가?"),
    ("쇠를 치듯 두 음(시, 미)이 울리고 짧게 되울린다", "쇠붙이 같은가? 자주 들어도 귀가 아프지 않은가?"),
    ("재빨리 솟고 곧 끝난다. 바람이 조금 섞인다", "가볍게 뛰는 느낌인가? 자주 들려도 성가시지 않은가?"),
    ("딱 하고, 낮은 몸통이 뚝 떨어진다", "맞은 느낌이 나는가? 폭발보다 확실히 작고 짧은가?"),
    ("터지고, 배를 때리고, 어두워지며 깔리고, 파편이 양쪽으로 튄다", "무겁고 큰가? 파편이 잡음처럼 거슬리지 않는가?"),
    ("높은 데서 단숨에 떨어진다", "쏘았다는 것이 바로 들리는가? 날카로워 피곤하지 않은가?"),
    ("도, 미, 솔, 높은 도를 밟고 올라가 반짝인다", "좋은 일이 생긴 것 같은가? 너무 길지 않은가?"),
    ("떨리며 어두워지고 내려앉다가, 끝에 쿵 한다", "끝났다는 무게가 있는가? 쿵 소리가 어색하지 않은가?"),
    ("위로 한 번. 부드럽다", "골랐다는 것이 분명한가? 높아서 거슬리지 않는가?"),
    ("아래로 한 번. 어둡고 조금 부딪친다", "확인의 반대로 들리는가? 지나치게 기분 나쁘지 않은가?"),
];
/// 맞히기의 차례. 헷갈리기 쉬운 짝은 떨어뜨려 놓았다
const BLIND: [usize; 10] = [5, 0, 9, 4, 6, 1, 3, 8, 7, 2];

/// 간격을 두고 이은 소리들. 찾기 쉽게, 파일의 시각으로 초가 딱 떨어지는 때에 시작한다
#[derive(Default)]
struct Reel(Vec<i16>);
impl Reel {
    /// 앞의 소리가 되울림까지 사라지고 적어도 gap 밀리초 뒤에 잇는다. 파일에서 시작하는 때(초)를 돌려준다
    fn add(&mut self, sound: &[i16], gap: i64) -> i64 {
        let gap = if self.0.is_empty() { 0 } else { gap };
        let before = LEAD as i64 + self.0.len() as i64 / 2 + gap * RATE / 1000;
        let at = (before + RATE - 1) / RATE;
        self.0.resize((at * RATE) as usize * 2 - LEAD * 2, 0);
        self.0.extend(sound);
        at
    }
    fn file(mut self) -> Vec<u8> {
        self.0.resize(self.0.len() + RATE as usize, 0);
        wav_wide(&self.0)
    }
}
fn clock(at: i64) -> String {
    format!("{}:{:02}", at / 60, at % 60)
}

/// 가장 큰 0.1초의 크기 (dB. 0 이면 표본이 줄곧 끝에 닿아 있는 것)
fn loudest(v: &[i16]) -> f64 {
    let (window, hop) = (RATE as usize / 10 * 2, RATE as usize / 40 * 2);
    let power = |v: &[i16]| v.iter().map(|x| (*x as f64 / 32768.0).powi(2)).sum::<f64>() / window as f64;
    let most = (0..v.len().div_ceil(hop)).map(|i| power(&v[i * hop..v.len().min(i * hop + window)])).fold(1e-12, f64::max);
    most.log10() * 10.0
}

/// 파일의 이름과 내용. 마지막 것이 안내다
pub fn audition() -> Vec<(String, Vec<u8>)> {
    let both: Vec<[Vec<i16>; 2]> = (0..10).map(|i| [&CLASSIC[i].1, &PRESETS[i].1].map(listen)).collect();
    let mut files = vec![];
    let mut old = Reel::default();
    let mut new = Reel::default();
    let mut ab = Reel::default();
    let mut rows = vec![];
    for (i, ((name, _), [a, b])) in PRESETS.iter().zip(&both).enumerate() {
        let file = format!("{:02}-{name}.wav", i + 1);
        files.push((format!("old/{file}"), wav_wide(a)));
        files.push((format!("new/{file}"), wav_wide(b)));
        let mut twice = Reel::default();
        for v in [a, b, a, b] {
            twice.add(v, 400);
        }
        files.push((format!("ab/{file}"), twice.file()));
        rows.push([old.add(a, 1000), new.add(b, 1000), ab.add(a, 1500), ab.add(b, 400)]);
    }
    let mut blind = Reel::default();
    let quiz: Vec<(i64, usize)> = BLIND.iter().map(|i| (blind.add(&both[*i][1], 2500), blind.add(&both[*i][1], 700), *i)).map(|(at, _, i)| (at, i)).collect();
    // 같은 소리를 다섯 곳에서, 세 자리에서
    let hit = PRESETS[3].1;
    let spaces = [("마른 소리", Space::Dry), ("Room (방)", Space::Room), ("Hall (홀)", Space::Hall), ("Cave (동굴)", Space::Cave), ("Echo (메아리)", Space::Echo)];
    let mut places = Reel::default();
    let there = spaces.map(|(n, reverb)| (places.add(&listen(&Shape { reverb, wet: if reverb == Space::Dry { 0 } else { 60 }, ..hit }), 1000), n));
    let mut sides = Reel::default();
    let seats = [("왼쪽", -100), ("가운데", 0), ("오른쪽", 100)].map(|(n, pan)| (sides.add(&listen(&Shape { pan, ..PRESETS[8].1 }), 1000), n));
    for (name, reel) in [("ab-all.wav", ab), ("new-all.wav", new), ("old-all.wav", old), ("blind.wav", blind), ("places.wav", places), ("left-right.wav", sides)] {
        files.push((name.into(), reel.file()));
    }

    let mut t = INTRO.replace("0:{explosion}", &clock(rows[4][0]));
    let list = |v: &[(i64, String)]| v.iter().map(|(at, n)| format!("     {:>5}   {n}\n", clock(*at))).collect::<String>();
    let line = "______________________________";
    t += "\n\n1. 맞히기: blind.wav\n\n   새것 열 가지가 뒤섞여 두 번씩 나온다. 게임에서 무슨 일이 일어난 소리인지 적는다.\n   이름은 줍기, 동전, 뛰기, 맞기, 폭발, 레이저, 강화, 죽음, 확인, 취소. 정답은 맨 아래에 있다.\n\n";
    t += &list(&quiz.iter().map(|(at, _)| (*at, line.into())).collect::<Vec<_>>());
    t += "\n   맞힌 수: ____ / 10    헷갈린 짝: ____________________\n";
    t += "\n\n2. 번갈아 듣기: ab-all.wav\n\n   열 가지마다 옛것이 먼저, 새것이 나중이다. 다시 듣고 싶은 것은 ab 폴더의 파일에 두 번씩 있다.\n";
    for (i, ((name, _), (aim, ask))) in PRESETS.iter().zip(ASK).enumerate() {
        let louder = loudest(&both[i][1]) - loudest(&both[i][0]);
        let size = if louder.abs() < 0.95 { "크기는 비슷하다".into() } else { format!("새것이 {:.0}dB {}", louder.abs(), if louder > 0.0 { "크다" } else { "작다" }) };
        write!(
            t,
            "\n   {:>2}. {name}   옛것 {}   새것 {}   ({size})\n       노린 것: {aim}\n       물음: {ask}\n       [ ] 새것이 낫다   [ ] 비슷하다   [ ] 옛것이 낫다\n       고칠 점: {line}\n",
            i + 1,
            clock(rows[i][2]),
            clock(rows[i][3])
        )
        .unwrap();
    }
    t += "\n   큰 소리는 그것만으로 더 좋게 들리기 쉽다. 크기가 다르다고 적힌 것은 그만큼 감안한다.\n";
    t += "\n\n3. 이어서 듣기: new-all.wav (옛것만은 old-all.wav)\n\n";
    t += &list(&PRESETS.iter().zip(&rows).map(|((n, _), r)| (r[1], n.to_string())).collect::<Vec<_>>());
    t += OUTRO;
    t += "\n\n5. 울리는 곳과 좌우\n\n   places.wav: 같은 소리(맞기)를 다섯 곳에서 튼다. 눈을 감아도 어디인지 구별되는가?\n\n";
    t += &list(&there.map(|(at, n)| (at, n.to_string())));
    t += "\n   left-right.wav: 헤드폰으로 듣는다. 적힌 쪽에서 들리는가? 반대이면 헤드폰을 바꿔 쓴 것이거나 결함이다.\n\n";
    t += &list(&seats.map(|(at, n)| (at, n.to_string())));
    t +=
        "\n\n6. 기계가 잰 것 (좋다는 뜻이 아니다)\n\n   길이와 꼬리(되울림)는 밀리초, 봉우리와 치우침은 낼 수 있는 가장 큰 표본에 견준 %, 넘침은 잘린 표본의 수,\n   크기는 가장 큰 0.1초의 dB 다.\n\n";
    t += "   이름        판   길이  꼬리  봉우리 왼/오  치우침  넘침   크기\n";
    for (k, table) in [&CLASSIC, &PRESETS].into_iter().enumerate() {
        for (i, (name, s)) in table.iter().enumerate() {
            let m = measure(s);
            let peak = &m["left_right_peak_percent"];
            let row = format!(
                "{:>5} {:>5} {:>8} / {:<3} {:>6} {:>5}",
                m["ms"].to_string(),
                m["tail_ms"].to_string(),
                peak[0].to_string(),
                peak[1].to_string(),
                m["dc_percent"].to_string(),
                m["clipped"].to_string()
            );
            writeln!(t, "   {name:<10}  {} {row} {:>7.1}", ["옛", "새"][k], loudest(&both[i][k])).unwrap();
        }
        t += "\n";
    }
    t += "\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n정답 (맞히기를 끝낸 뒤에 본다)\n\n";
    t += &list(&quiz.iter().map(|(at, i)| (*at, PRESETS[*i].0.to_string())).collect::<Vec<_>>());
    // 메모장이 한글과 줄을 알아보게
    files.push((GUIDE.into(), format!("\u{feff}{}", t.replace('\n', "\r\n")).into_bytes()));
    files
}

const INTRO: &str = "moru 효과음 청취 안내

   효과음 열 가지를 여러 층으로 다시 지었다. 옛것보다 나은지는 아직 아무도 모른다.
   기계는 길이와 크기와 높이만 잴 수 있다. 이 글의 빈칸을 채우는 것이 판정이다.

   들은 사람: ______________   날짜: ______________   스피커 / 헤드폰: ______________


준비

   - 늘 쓰는 스피커로 듣고, 좌우(5번)는 헤드폰으로 듣는다.
   - 음량은 old-all.wav 의 폭발(0:{explosion})이 조금 크다 싶을 만큼 맞추고, 끝까지 바꾸지 않는다.
   - 모든 파일의 앞은 1.5초쯤 일부러 비워 두었다. 플레이어가 장치를 켜는 동안 앞을 놓치기 때문이다.
   - 1번을 가장 먼저 한다. 새것을 먼저 들으면 맞히기가 되지 않는다.
   - 소리는 모두 게임에서 음량 100 으로 한 번 튼 그대로다. 크기를 맞추거나 다듬지 않았다.";

const OUTRO: &str = "

4. 꼭 구별되어야 하는 것

   [ ] 줍기(Pickup) 와 동전(Coin) 이 다른 일로 들린다
   [ ] 확인(Confirm) 과 취소(Cancel) 가 서로 반대로 들린다
   [ ] 폭발(Explosion) 이 맞기(Hit) 보다 무겁고 길다
   [ ] 강화(Powerup) 는 좋은 일, 죽음(Death) 은 나쁜 일로 들린다
   [ ] 열 가지 가운데 깨지거나, 딱 소리가 나거나, 갑자기 끊기는 것이 없다
   [ ] 게임 안에서 음악과 함께 들어도 묻히거나 튀지 않는다 (moru run genres/topdown_fx 로 확인)
";

#[cfg(test)]
mod tests {
    use super::*;

    /// 안내에 적은 시각에 정말 그 소리가 있다. 파일의 앞은 비었고, 소리와 소리 사이는 조용하다
    #[test]
    fn the_guide_points_at_the_right_moments() {
        let files = audition();
        let get = |n: &str| files.iter().find(|f| f.0 == n).unwrap_or_else(|| panic!("{n}")).1.as_slice();
        let samples = |n: &str| -> Vec<i16> { get(n)[44..].chunks(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect() };
        let guide = String::from_utf8(get(GUIDE).to_vec()).unwrap().replace("\r\n", "\n");
        assert!(guide.starts_with("\u{feff}moru 효과음 청취 안내") && files.len() == 37 && files.iter().filter(|f| f.0.ends_with(".wav")).all(|f| f.1.starts_with(b"RIFF")));
        let second = |t: &str| t.split_once(':').map(|(m, s)| (m.trim().parse::<usize>().unwrap() * 60 + s.trim().parse::<usize>().unwrap()) * RATE as usize * 2).unwrap();
        // 파일의 그 자리에 그 소리가 그대로 있고, 바로 앞은 0.35초 넘게 비었다
        let there = |v: &[i16], at: &str, s: &Shape| {
            let (at, want) = (second(at), listen(s));
            assert!(v[at..at + want.len()] == want[..] && v[at - RATE as usize * 7 / 10..at].iter().all(|x| *x == 0));
        };
        let (ab, new, old, blind) = (samples("ab-all.wav"), samples("new-all.wav"), samples("old-all.wav"), samples("blind.wav"));
        let (list, answers) = (guide.split("3. 이어서 듣기").nth(1).unwrap(), guide.split("정답 (").nth(1).unwrap());
        for (i, ((name, s), (_, was))) in PRESETS.iter().zip(&CLASSIC).enumerate() {
            let row = guide.lines().find(|l| l.contains(&format!("{name}   옛것 "))).unwrap();
            let at = |k: &str| row.split(k).nth(1).unwrap().split_whitespace().next().unwrap().to_string();
            there(&ab, &at("옛것 "), was);
            there(&ab, &at("새것 "), s);
            let time = |text: &str| text.lines().find(|l| l.split_whitespace().nth(1) == Some(name)).unwrap().split_whitespace().next().unwrap().to_string();
            there(&new, &time(list), s);
            there(&blind, &time(answers), s);
            for (kind, s) in [("old", was), ("new", s)] {
                let v = samples(&format!("{kind}/{:02}-{name}.wav", i + 1));
                assert!(v[..LEAD * 2].iter().all(|x| *x == 0) && v[LEAD * 2..] == listen(s)[..]);
            }
        }
        // 옛것은 좌우가 같고 되울리지 않는다. 어느 파일에도 잘린 표본이 없다
        assert!(old.chunks(2).all(|v| v[0] == v[1]));
        for (n, _) in files.iter().filter(|f| f.0.ends_with(".wav")) {
            assert!(samples(n).iter().all(|x| x.unsigned_abs() < 32_000), "{n}");
        }
        // 왼쪽 끝은 왼쪽에서, 오른쪽 끝은 오른쪽에서 난다. 반대쪽에는 방의 되울림만 옅게 남는다
        let v = samples("left-right.wav");
        // 새것은 옛것과 크기가 비슷하다. 그래야 쓰던 게임에서 음악과의 균형이 그대로다
        for ((name, s), (_, was)) in PRESETS.iter().zip(&CLASSIC) {
            let more = loudest(&listen(s)) - loudest(&listen(was));
            assert!(more.abs() < 3.0, "{name} {more:.1}dB");
        }
        let loud = |from: usize, ear: usize| v[from * RATE as usize * 2..].iter().take(RATE as usize).skip(ear).step_by(2).map(|x| x.unsigned_abs() as i64).max().unwrap();
        assert!(loud(2, 0) > 6 * loud(2, 1) && loud(6, 1) > 6 * loud(6, 0) && loud(4, 0) * 10 > loud(4, 1) * 9 && loud(4, 1) * 10 > loud(4, 0) * 9);
    }
}
