//! 준비된 효과음의 표.
//!
//! `PRESETS` 가 게임이 이름으로 쓰는 것이고, `CLASSIC` 은 파형 하나로 되어 있던 옛것이다. 옛것은 게임에서 이름으로 고를 수 없고,
//! 옛 합성기가 그대로인지 보는 시험과, 사람이 옛것과 새것을 번갈아 듣는 파일(`moru sound --presets`)에 쓴다.
//! 저마다 무엇을 노렸는지는 docs/SOUND_DESIGN_GUIDE.md 에 있다. 노린 대로 들리는지는 사람만 안다.
//!
//! 새것은 옛것에 덮어쓰던 게임이 그대로 되게 지었다: 길이와 중요한 정도가 같고, 네모파이던 바탕은 네모파이고(duty 를 적을 수 있다),
//! attack 과 sustain 은 옛것보다 길지 않다.

use crate::ir::{Shape, Space::*, Tone, Wave::*, LAYERS};

/// 아무것도 적지 않은 층. 파형과 높이는 바탕을 따른다
const T: Tone = Tone::PLAIN;

/// 층들. 때는 소리의 길이가 ms 일 때의 것이다
const fn layers<const N: usize>(ms: i64, all: [Tone; N]) -> [Option<Tone>; LAYERS] {
    let mut out = [None; LAYERS];
    let mut i = 0;
    while i < N {
        out[i] = Some(Tone { of: ms, ..all[i] });
        i += 1;
    }
    out
}

/// 준비된 효과음. 이름은 게임에서 하는 일이고, 모든 값은 sound 안에서 바꿀 수 있다
pub static PRESETS: [(&str, Shape); 10] = [
    // 재빨리 솟고, 그 위에서 높은 두 점이 반짝인다
    (
        "Pickup",
        Shape {
            layers: layers(
                120,
                [
                    Tone { wave: Triangle, ms: 120, volume: 100, sustain: 22, curve: 2, ..T },
                    Tone { wave: Sine, at: 28, ms: 60, pitch: 300, volume: 75, curve: 2, pan: -20, ..T },
                    Tone { wave: Sine, at: 52, ms: 68, pitch: 400, volume: 90, curve: 2, pan: 20, ..T },
                    Tone { wave: Noise, ms: 10, volume: 30, high_pass: 5000, curve: 2, ..T },
                ],
            ),
            ..Shape { wave: Square, duty: 25, freq: 620, slide: 700, slide_ms: 40, slide_curve: 2, ms: 120, volume: 50, attack: 1, sustain: 10, curve: 2, low_pass: 9000, ..Shape::PLAIN }
        },
    ),
    // 두 음(시에서 미로)을 쇠를 치듯이. 2.76배와 5.4배는 쇠막대가 울리는 높이라 배음과 어긋난다
    (
        "Coin",
        Shape {
            reverb: Room,
            wet: 20,
            layers: layers(
                420,
                [
                    Tone { wave: Sine, at: 70, ms: 350, volume: 75, attack: 2, ..T },
                    Tone { wave: Sine, ms: 70, pitch: 276, volume: 110, curve: 3, ..T },
                    Tone { wave: Sine, at: 70, ms: 200, pitch: 276, volume: 140, curve: 4, ..T },
                    Tone { wave: Sine, ms: 50, pitch: 540, volume: 80, curve: 3, pan: -30, ..T },
                    Tone { wave: Sine, at: 70, ms: 130, pitch: 540, volume: 110, curve: 4, pan: 30, ..T },
                    Tone { wave: Noise, at: 70, ms: 14, volume: 60, high_pass: 7000, curve: 2, ..T },
                ],
            ),
            ..Shape { wave: Square, freq: 988, jump: 331, jump_at: 70, ms: 420, volume: 48, attack: 2, sustain: 110, curve: 3, low_pass: 5000, sweep: -3000, ..Shape::PLAIN }
        },
    ),
    // 처음에 빨리 솟고 곧 끝난다. 바람 소리가 조금 섞인다
    (
        "Jump",
        Shape {
            layers: layers(
                190,
                [
                    Tone { wave: Sine, ms: 190, volume: 55, sustain: 40, curve: 2, ..T },
                    Tone { wave: Triangle, at: 20, ms: 170, pitch: 200, volume: 45, attack: 8, curve: 2, ..T },
                    Tone { wave: Noise, ms: 80, volume: 25, attack: 3, high_pass: 2500, curve: 2, ..T },
                ],
            ),
            ..Shape { wave: Square, duty: 30, freq: 240, slide: 430, slide_curve: 2, ms: 190, volume: 50, attack: 2, sustain: 40, curve: 2, low_pass: 3500, sweep: 4000, ..Shape::PLAIN }
        },
    ),
    // 짧은 딱 소리 뒤에, 뚝 떨어지는 낮은 몸통
    (
        "Hit",
        Shape {
            layers: layers(
                140,
                [
                    Tone { wave: Noise, ms: 18, volume: 80, attack: 1, sustain: 5, high_pass: 1800, curve: 2, ..T },
                    Tone { wave: Noise, ms: 80, volume: 100, sustain: 10, low_pass: 2600, sweep: -2200, resonance: 40, curve: 2, ..T },
                    Tone { wave: Saw, noise: 60, ms: 60, pitch: 180, volume: 70, sustain: 5, low_pass: 3500, curve: 2, ..T },
                ],
            ),
            ..Shape { wave: Triangle, freq: 330, slide: -250, slide_ms: 70, slide_curve: 3, ms: 140, volume: 82, attack: 1, sustain: 15, curve: 2, ..Shape::PLAIN }
        },
    ),
    // 한 번에 터지고(잡음), 배를 때리고(사인), 어두워지며 깔리고, 파편이 양쪽으로 튄다
    (
        "Explosion",
        Shape {
            priority: 7,
            reverb: Hall,
            wet: 30,
            layers: layers(
                800,
                [
                    Tone { wave: Sine, ms: 480, freq: 150, slide: -108, slide_ms: 160, slide_curve: 3, volume: 75, attack: 2, sustain: 70, curve: 2, ..T },
                    Tone { wave: Noise, ms: 50, volume: 90, low_pass: 9000, curve: 2, ..T },
                    Tone { wave: Noise, ms: 800, volume: 45, attack: 20, sustain: 150, low_pass: 300, resonance: 20, ..T },
                    Tone { wave: Noise, at: 110, ms: 690, volume: 60, grain: 40, sustain: 250, low_pass: 9000, high_pass: 1500, curve: 2, pan: -40, ..T },
                    Tone { wave: Noise, at: 170, ms: 630, volume: 50, grain: 26, sustain: 250, high_pass: 3000, curve: 2, pan: 40, ..T },
                ],
            ),
            ..Shape { wave: Saw, noise: 100, freq: 3000, slide: -2800, slide_curve: 2, ms: 800, volume: 97, attack: 2, sustain: 90, curve: 2, low_pass: 6500, sweep: -5900, ..Shape::PLAIN }
        },
    ),
    // 높은 데서 단숨에 떨어진다. 살짝 어긋난 두 줄과 한 옥타브 아래가 함께 간다
    (
        "Laser",
        Shape {
            reverb: Room,
            wet: 14,
            layers: layers(
                210,
                [
                    Tone { ms: 210, pitch: 101, volume: 80, attack: 2, sustain: 30, curve: 2, low_pass: 9000, sweep: -7000, resonance: 35, ..T },
                    Tone { ms: 210, pitch: 50, volume: 45, attack: 2, sustain: 30, curve: 2, low_pass: 3000, ..T },
                    Tone { wave: Noise, at: 2, ms: 14, volume: 45, attack: 1, sustain: 5, high_pass: 3000, curve: 2, ..T },
                ],
            ),
            ..Shape {
                duty: 25,
                freq: 1700,
                slide: -1450,
                slide_curve: 3,
                ms: 210,
                volume: 54,
                attack: 2,
                sustain: 20,
                curve: 2,
                low_pass: 9000,
                sweep: -7000,
                resonance: 35,
                high_pass: 200,
                wave: Square,
                ..Shape::PLAIN
            }
        },
    ),
    // 도, 미, 솔, 높은 도. 마지막 음은 떨리고 그 위로 반짝임이 얹힌다
    (
        "Powerup",
        Shape {
            priority: 6,
            reverb: Hall,
            wet: 20,
            layers: layers(
                620,
                [
                    Tone { at: 85, ms: 260, pitch: 126, attack: 2, sustain: 60, curve: 3, low_pass: 7000, pan: -20, ..T },
                    Tone { at: 170, ms: 260, pitch: 150, attack: 2, sustain: 60, curve: 3, low_pass: 7000, pan: 20, ..T },
                    Tone { at: 255, ms: 365, pitch: 200, volume: 110, vibrato: 14, vibrato_rate: 7, attack: 2, sustain: 160, curve: 2, low_pass: 8000, ..T },
                    Tone { wave: Sine, at: 255, ms: 300, pitch: 400, volume: 45, attack: 2, sustain: 40, curve: 2, pan: 30, ..T },
                    Tone { wave: Sine, at: 325, ms: 280, pitch: 600, volume: 40, attack: 2, sustain: 30, curve: 2, pan: -30, ..T },
                    Tone { wave: Triangle, at: 255, ms: 365, pitch: 200, volume: 50, attack: 4, sustain: 100, curve: 2, ..T },
                ],
            ),
            ..Shape { wave: Square, duty: 25, freq: 523, ms: 620, volume: 44, attack: 2, sustain: 60, curve: 6, low_pass: 7000, ..Shape::PLAIN }
        },
    ),
    // 떨리며 어두워지고 내려앉다가, 끝에 쿵 하고 쓰러진다
    (
        "Death",
        Shape {
            priority: 8,
            reverb: Hall,
            wet: 25,
            layers: layers(
                900,
                [
                    Tone { ms: 900, pitch: 98, volume: 80, attack: 3, sustain: 160, curve: 2, low_pass: 2800, sweep: -2300, pan: -30, ..T },
                    Tone { wave: Square, duty: 50, ms: 900, pitch: 50, volume: 60, attack: 3, sustain: 160, curve: 2, low_pass: 900, pan: 20, ..T },
                    Tone { wave: Noise, ms: 40, volume: 60, low_pass: 4000, curve: 2, ..T },
                    Tone { wave: Triangle, at: 560, ms: 340, freq: 130, slide: -85, slide_ms: 110, slide_curve: 3, attack: 4, sustain: 40, curve: 2, ..T },
                    Tone { wave: Noise, at: 560, ms: 180, volume: 60, attack: 4, low_pass: 700, sweep: -500, resonance: 10, curve: 2, ..T },
                ],
            ),
            ..Shape {
                wave: Saw,
                freq: 440,
                slide: -365,
                vibrato: 12,
                vibrato_rate: 5,
                ms: 900,
                volume: 50,
                attack: 2,
                sustain: 160,
                curve: 2,
                low_pass: 2800,
                sweep: -2300,
                resonance: 25,
                ..Shape::PLAIN
            }
        },
    ),
    // 다섯 음 위로 한 번 (미에서 시로). 부드럽고 높은 소리가 적다
    (
        "Confirm",
        Shape {
            priority: 6,
            reverb: Room,
            wet: 10,
            layers: layers(
                190,
                [
                    Tone { wave: Sine, ms: 55, pitch: 200, volume: 45, curve: 3, ..T },
                    Tone { wave: Sine, at: 55, ms: 135, pitch: 200, volume: 55, curve: 3, ..T },
                    Tone { wave: Sine, at: 55, ms: 70, pitch: 300, volume: 22, curve: 3, ..T },
                ],
            ),
            ..Shape { wave: Triangle, freq: 660, jump: 330, jump_at: 55, ms: 190, volume: 46, attack: 2, sustain: 60, curve: 2, ..Shape::PLAIN }
        },
    ),
    // 다섯 음 아래로 한 번. 어둡고, 뒤의 음은 반음 어긋난 것과 부딪친다
    (
        "Cancel",
        Shape {
            priority: 6,
            layers: layers(
                200,
                [
                    Tone { wave: Square, duty: 50, ms: 200, pitch: 50, volume: 50, attack: 2, sustain: 55, curve: 2, low_pass: 700, ..T },
                    Tone { at: 55, ms: 145, pitch: 106, volume: 55, attack: 2, sustain: 20, curve: 2, ..T },
                ],
            ),
            ..Shape { wave: Triangle, freq: 520, slide: -30, jump: -170, jump_at: 55, ms: 200, volume: 52, attack: 2, sustain: 55, curve: 2, low_pass: 1800, ..Shape::PLAIN }
        },
    ),
];

/// 옛 준비된 효과음. 적힌 숫자를 게임에 그대로 옮기면 지금도 표본까지 같은 소리가 난다
pub static CLASSIC: [(&str, Shape); 10] = {
    const O: Shape = Shape { attack: 2, ..Shape::PLAIN };
    [
        ("Pickup", Shape { wave: Square, freq: 620, slide: 560, ms: 120, volume: 30, sustain: 25, ..O }),
        ("Coin", Shape { wave: Square, freq: 988, jump: 331, jump_at: 70, ms: 420, volume: 28, sustain: 110, ..O }),
        ("Jump", Shape { wave: Square, duty: 35, freq: 240, slide: 430, ms: 190, volume: 32, sustain: 40, low_pass: 5000, ..O }),
        ("Hit", Shape { wave: Saw, noise: 65, freq: 480, slide: -400, ms: 140, volume: 60, sustain: 15, low_pass: 6000, ..O }),
        ("Explosion", Shape { wave: Saw, noise: 100, freq: 2400, slide: -2250, ms: 800, volume: 85, attack: 4, sustain: 90, low_pass: 2600, priority: 7, ..O }),
        ("Laser", Shape { wave: Square, duty: 25, freq: 1700, slide: -1450, ms: 210, volume: 40, sustain: 20, high_pass: 200, ..O }),
        ("Powerup", Shape { wave: Square, freq: 360, slide: 720, vibrato: 45, vibrato_rate: 14, ms: 620, volume: 28, sustain: 260, priority: 6, ..O }),
        ("Death", Shape { wave: Saw, noise: 12, freq: 560, slide: -490, vibrato: 35, vibrato_rate: 9, ms: 900, volume: 42, sustain: 160, low_pass: 3500, priority: 8, ..O }),
        ("Confirm", Shape { wave: Triangle, freq: 660, jump: 330, jump_at: 55, ms: 190, volume: 42, sustain: 60, priority: 6, ..O }),
        ("Cancel", Shape { wave: Triangle, freq: 520, jump: -170, jump_at: 55, ms: 200, volume: 42, sustain: 60, priority: 6, ..O }),
    ]
};
