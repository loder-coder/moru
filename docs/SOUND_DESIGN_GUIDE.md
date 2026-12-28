# 준비된 효과음의 설계

효과음 열 가지를 저마다 무엇을 노리고 어떻게 지었는가. 쓰는 법은 [LANGUAGE](LANGUAGE.md#소리), 합성기가 하는 일은 [소리를 만드는 법](SOUND_SYNTHESIS.md)에 있다.

사용자가 2026-12-28에 받아들이고 다음 단위로 가라고 했지만 **들은 느낌은 받지 않았다.** 아래의 "예상 인상"은 지은 쪽(AI)의 예상이고, AI는 듣지 못한다. 기계가 확인한 것은 노린 **모양**(높이, 때, 밝기, 길이)이 정말 그런가까지다. 옛것보다 나은지는 `moru sound --presets -o 폴더`로 뽑은 파일을 사람이 듣고 안내의 빈칸에 적어 정한다.

바꾼 까닭: 2026-12-28에 사람이 옛것을 처음 듣고 "조금 밋밋하다"고 했다. 옛것은 소리 하나가 파형 하나와 잡음뿐이었다. 효과음의 수는 늘리지 않고, 같은 열 가지로 상황이 구별되게 하는 것이 목표다.

## 헷갈리면 안 되는 짝

| 짝 | 무엇으로 가르는가 |
|---|---|
| 줍기와 동전 | 줍기는 한 번에 **미끄러져** 오르고 마르다. 동전은 두 음을 **따로 치고**, 쇳소리가 있고, 세 배 길고, 짧게 되울린다 |
| 확인과 취소 | 확인은 **위로**, 맑고 밝게. 취소는 **아래로**, 어둡고 반음이 부딪친다. 길이와 치는 꼴은 같아서 짝으로 들린다 |
| 폭발과 맞기 | 폭발은 여섯 배쯤 길고, 배에 오는 낮은 소리(42Hz까지)와 양쪽의 파편과 긴 되울림이 있다. 맞기는 딱 소리와 짧은 몸통뿐이고 마르다 |
| 강해짐과 죽음 | 강해짐은 음을 밟고 올라가 밝게 끝난다. 죽음은 미끄러져 내려가 어둡게 끝난다 |

줍기, 뛰기, 맞기, 취소는 되울리지 않는다. 자주 겹치거나 또렷해야 하는 소리다. 동전, 쏘기, 확인은 방에서 0.2초쯤 옅게, 드물고 큰 일(폭발, 강해짐, 죽음)만 홀에서 길게 울린다.

## 열 가지

선언은 그 효과음을 숫자로 모두 풀어 적은 것이다. 게임에 그대로 옮겨도 `preset:`과 같은 소리가 나고, 고쳐 쓰는 출발점이 된다. 시험이 이 선언들을 읽어 엔진의 표와 표본까지 같은지 본다(`tests/sound.rs`).

### 1. Pickup: 줍기

| | |
|---|---|
| 목적 | 작은 것을 주웠다. 자주 나므로 짧고 가벼워야 한다 |
| 파형 구성 | 좁은 네모파와 세모파가 몸통, 사인이 반짝임 |
| 레이어 | 5: 바탕, 같은 높이의 세모파, 28ms에 3배 높이의 점(왼쪽), 52ms에 4배 높이의 점(오른쪽), 시작의 잡음 |
| 높이 (Pitch Envelope) | 620Hz에서 1320Hz까지 40ms 만에. 처음에 가장 빨리 오르고 거기서 머문다 |
| 크기 (Amplitude Envelope) | 1ms에 커져 바로 굽어 사라진다. 몸통이 주는 동안 두 점이 차례로 켜진다 |
| 잡음 | 시작 10ms, 5kHz 위만. 손에 닿는 느낌 |
| 길이 | 120ms. 되울리지 않는다 |
| 예상 인상 | 가볍고 밝은 '또롱' |

```
sound pickup { wave: Square, duty: 25, freq: 620, slide: 700, slide_ms: 40, slide_curve: 2, ms: 120, volume: 50, attack: 1, sustain: 10, curve: 2, low_pass: 9000
  layer { wave: Triangle, ms: 120, volume: 100, sustain: 22, curve: 2 }
  layer { wave: Sine, at: 28, ms: 60, pitch: 300, volume: 75, curve: 2, pan: -20 }
  layer { wave: Sine, at: 52, ms: 68, pitch: 400, volume: 90, curve: 2, pan: 20 }
  layer { wave: Noise, ms: 10, volume: 30, high_pass: 5000, curve: 2 } }
```

### 2. Coin: 동전

| | |
|---|---|
| 목적 | 값어치 있는 것을 얻었다. 줍기보다 귀하게 |
| 파형 구성 | 네모파와 사인이 음을, 배음과 어긋난 사인이 쇳소리를 낸다 |
| 레이어 | 7: 바탕, 둘째 음의 사인, 2.76배 높이 둘(음마다 하나), 5.4배 높이 둘(왼쪽, 오른쪽), 둘째 음을 치는 잡음 |
| 높이 (Pitch Envelope) | 시(988Hz)에서 70ms 뒤 미(1319Hz)로 뛴다. 미끄러지지 않는다 |
| 크기 (Amplitude Envelope) | 두 번 친다. 쇳소리는 0.1초 안에 거의 사라지고 맑은 음이 남는다 |
| 잡음 | 둘째 음의 처음 14ms, 7kHz 위만 |
| 길이 | 420ms, 방의 되울림 0.17초 |
| 예상 인상 | 쇠를 치는 '띵–링'. 줍기보다 세 배 길고 쇳소리가 있다 |

```
sound coin { wave: Square, freq: 988, jump: 331, jump_at: 70, ms: 420, volume: 48, attack: 2, sustain: 110, curve: 3, low_pass: 5000, sweep: -3000, reverb: Room, wet: 20
  layer { wave: Sine, at: 70, ms: 350, volume: 75, attack: 2 }
  layer { wave: Sine, ms: 70, pitch: 276, volume: 110, curve: 3 }
  layer { wave: Sine, at: 70, ms: 200, pitch: 276, volume: 140, curve: 4 }
  layer { wave: Sine, ms: 50, pitch: 540, volume: 80, curve: 3, pan: -30 }
  layer { wave: Sine, at: 70, ms: 130, pitch: 540, volume: 110, curve: 4, pan: 30 }
  layer { wave: Noise, at: 70, ms: 14, volume: 60, high_pass: 7000, curve: 2 } }
```

### 3. Jump: 뛰기

| | |
|---|---|
| 목적 | 뛰었다. 가장 자주 나는 소리라 성가시지 않아야 한다 |
| 파형 구성 | 좁은 네모파와 사인이 몸통 |
| 레이어 | 4: 바탕, 같은 높이의 사인, 20ms에 한 옥타브 위의 세모파, 바람 같은 잡음 |
| 높이 (Pitch Envelope) | 240Hz에서 670Hz로. 처음 절반에 4분의 3을 오른다 |
| 크기 (Amplitude Envelope) | 40ms쯤 머물고 굽어 사라진다. 거르개가 함께 열려 끝으로 갈수록 밝다 |
| 잡음 | 처음 80ms, 2.5kHz 위만, 작게 |
| 길이 | 190ms. 되울리지 않는다 |
| 예상 인상 | 가볍게 솟는 '뾱' |

```
sound jump { wave: Square, duty: 30, freq: 240, slide: 430, slide_curve: 2, ms: 190, volume: 50, attack: 2, sustain: 40, curve: 2, low_pass: 3500, sweep: 4000
  layer { wave: Sine, ms: 190, volume: 55, sustain: 40, curve: 2 }
  layer { wave: Triangle, at: 20, ms: 170, pitch: 200, volume: 45, attack: 8, curve: 2 }
  layer { wave: Noise, ms: 80, volume: 25, attack: 3, high_pass: 2500, curve: 2 } }
```

### 4. Hit: 맞기

| | |
|---|---|
| 목적 | 맞았거나 때렸다. 작고 짧지만 닿은 느낌이 있어야 한다 |
| 파형 구성 | 세모파가 몸통, 잡음과 거친 톱니파가 닿는 순간 |
| 레이어 | 4: 바탕, 딱 하는 잡음, 미끄러지며 어두워지는 잡음, 잡음 섞인 톱니파 |
| 높이 (Pitch Envelope) | 330Hz에서 80Hz로 70ms 만에 뚝 |
| 크기 (Amplitude Envelope) | 딱 소리 18ms, 거친 소리 60~80ms, 몸통 140ms. 갈수록 낮은 것만 남는다 |
| 잡음 | 세 층. 1.8kHz 위의 딱 소리, 2.6kHz에서 400Hz로 닫히는 소리, 톱니파에 섞인 60% |
| 길이 | 140ms. 되울리지 않는다 |
| 예상 인상 | 짧고 단단한 '퍽' |

```
sound hit { wave: Triangle, freq: 330, slide: -250, slide_ms: 70, slide_curve: 3, ms: 140, volume: 82, attack: 1, sustain: 15, curve: 2
  layer { wave: Noise, ms: 18, volume: 80, attack: 1, sustain: 5, high_pass: 1800, curve: 2 }
  layer { wave: Noise, ms: 80, volume: 100, sustain: 10, low_pass: 2600, sweep: -2200, resonance: 40, curve: 2 }
  layer { wave: Saw, noise: 60, ms: 60, pitch: 180, volume: 70, sustain: 5, low_pass: 3500, curve: 2 } }
```

### 5. Explosion: 폭발

| | |
|---|---|
| 목적 | 크게 터졌다. 맞기보다 무겁고, 넓고, 오래 남아야 한다 |
| 파형 구성 | 잡음이 몸통, 사인이 배에 오는 낮은 소리 |
| 레이어 | 6: 바탕의 거친 잡음, 낮은 사인, 터지는 순간의 잡음, 깔리는 낮은 울림, 파편 둘(왼쪽, 오른쪽) |
| 높이 (Pitch Envelope) | 잡음의 거칠기가 3000에서 200으로, 낮은 사인이 150Hz에서 42Hz로 내려앉는다 |
| 크기 (Amplitude Envelope) | 터짐 50ms → 몸통 → 깔림 800ms. 거르개가 6.5kHz에서 600Hz로 닫혀 어두워진다 |
| 잡음 | 거의 모두. 파편은 1초에 40번과 26번 튀는 알갱이 |
| 길이 | 800ms, 홀의 되울림 1.4초 |
| 예상 인상 | 무겁게 터지고 어두워지며 깔리는 '콰아앙'. 파편이 양쪽으로 튄다 |

```
sound explosion { wave: Saw, noise: 100, freq: 3000, slide: -2800, slide_curve: 2, ms: 800, volume: 97, attack: 2, sustain: 90, curve: 2, low_pass: 6500, sweep: -5900, priority: 7, reverb: Hall, wet: 30
  layer { wave: Sine, ms: 480, freq: 150, slide: -108, slide_ms: 160, slide_curve: 3, volume: 75, attack: 2, sustain: 70, curve: 2 }
  layer { wave: Noise, ms: 50, volume: 90, low_pass: 9000, curve: 2 }
  layer { wave: Noise, ms: 800, volume: 45, attack: 20, sustain: 150, low_pass: 300, resonance: 20 }
  layer { wave: Noise, at: 110, ms: 690, volume: 60, grain: 40, sustain: 250, low_pass: 9000, high_pass: 1500, curve: 2, pan: -40 }
  layer { wave: Noise, at: 170, ms: 630, volume: 50, grain: 26, sustain: 250, high_pass: 3000, curve: 2, pan: 40 } }
```

### 6. Laser: 쏘기

| | |
|---|---|
| 목적 | 쏘았다. 자주 나므로 짧고, 적의 소리와 겹쳐도 바로 들려야 한다 |
| 파형 구성 | 좁은 네모파 셋 |
| 레이어 | 4: 바탕, 1% 어긋난 같은 파형(두꺼워진다), 한 옥타브 아래, 시작의 딱 소리 |
| 높이 (Pitch Envelope) | 1700Hz에서 250Hz로. 처음에 가장 빨리 떨어진다 |
| 크기 (Amplitude Envelope) | 20~30ms 머물고 굽어 사라진다. 거르개를 세운 채 함께 닫는다 |
| 잡음 | 시작 14ms, 3kHz 위만 |
| 길이 | 210ms, 방의 되울림 0.23초 |
| 예상 인상 | 날카롭게 떨어지는 '피융' |

```
sound laser { duty: 25, freq: 1700, slide: -1450, slide_curve: 3, ms: 210, volume: 54, attack: 2, sustain: 20, curve: 2, low_pass: 9000, sweep: -7000, resonance: 35, high_pass: 200, wave: Square, reverb: Room, wet: 14
  layer { ms: 210, pitch: 101, volume: 80, attack: 2, sustain: 30, curve: 2, low_pass: 9000, sweep: -7000, resonance: 35 }
  layer { ms: 210, pitch: 50, volume: 45, attack: 2, sustain: 30, curve: 2, low_pass: 3000 }
  layer { wave: Noise, at: 2, ms: 14, volume: 45, attack: 1, sustain: 5, high_pass: 3000, curve: 2 } }
```

### 7. Powerup: 강해짐, 이김

| | |
|---|---|
| 목적 | 좋은 일이 생겼다. 드물게 나므로 길어도 된다 |
| 파형 구성 | 좁은 네모파가 음, 사인과 세모파가 위의 반짝임 |
| 레이어 | 7: 네 음(바탕과 층 셋, 좌우로 번갈아), 마지막 음 위의 2배와 3배 높이, 마지막 음의 세모파 |
| 높이 (Pitch Envelope) | 도(523Hz), 미, 솔, 높은 도를 85ms마다 밟는다. 마지막 음은 14Hz 폭으로 떨린다 |
| 크기 (Amplitude Envelope) | 음마다 새로 치고 굽어 사라진다. 마지막 음이 가장 크고 길다 |
| 잡음 | 없음 |
| 길이 | 620ms, 홀의 되울림 1.3초 |
| 예상 인상 | 밟고 올라가 반짝이며 끝나는 '도미솔도' |

```
sound powerup { wave: Square, duty: 25, freq: 523, ms: 620, volume: 44, attack: 2, sustain: 60, curve: 6, low_pass: 7000, priority: 6, reverb: Hall, wet: 20
  layer { at: 85, ms: 260, pitch: 126, attack: 2, sustain: 60, curve: 3, low_pass: 7000, pan: -20 }
  layer { at: 170, ms: 260, pitch: 150, attack: 2, sustain: 60, curve: 3, low_pass: 7000, pan: 20 }
  layer { at: 255, ms: 365, pitch: 200, volume: 110, vibrato: 14, vibrato_rate: 7, attack: 2, sustain: 160, curve: 2, low_pass: 8000 }
  layer { wave: Sine, at: 255, ms: 300, pitch: 400, volume: 45, attack: 2, sustain: 40, curve: 2, pan: 30 }
  layer { wave: Sine, at: 325, ms: 280, pitch: 600, volume: 40, attack: 2, sustain: 30, curve: 2, pan: -30 }
  layer { wave: Triangle, at: 255, ms: 365, pitch: 200, volume: 50, attack: 4, sustain: 100, curve: 2 } }
```

### 8. Death: 죽음

| | |
|---|---|
| 목적 | 끝났다. 다른 모든 소리보다 오래 남고, 무거워야 한다 |
| 파형 구성 | 톱니파 둘이 부딪치고, 네모파가 아래를 받친다. 끝은 세모파 |
| 레이어 | 6: 바탕, 2% 어긋난 같은 파형(왼쪽), 한 옥타브 아래의 네모파(오른쪽), 시작의 잡음, 560ms의 쿵(세모파), 그 잡음 |
| 높이 (Pitch Envelope) | 440Hz에서 75Hz로 고르게 내려앉으며 1초에 다섯 번 떨린다. 쿵은 130Hz에서 45Hz로 |
| 크기 (Amplitude Envelope) | 160ms 머물고 사라지다가 560ms에 쿵. 거르개가 2.8kHz에서 500Hz로 닫힌다 |
| 잡음 | 시작 40ms와 쿵의 180ms. 둘 다 어둡다 |
| 길이 | 900ms, 홀의 되울림 1.3초 |
| 예상 인상 | 기운이 빠지며 내려앉고, 끝에 '쿵' |

```
sound death { wave: Saw, freq: 440, slide: -365, vibrato: 12, vibrato_rate: 5, ms: 900, volume: 50, attack: 2, sustain: 160, curve: 2, low_pass: 2800, sweep: -2300, resonance: 25, priority: 8, reverb: Hall, wet: 25
  layer { ms: 900, pitch: 98, volume: 80, attack: 3, sustain: 160, curve: 2, low_pass: 2800, sweep: -2300, pan: -30 }
  layer { wave: Square, duty: 50, ms: 900, pitch: 50, volume: 60, attack: 3, sustain: 160, curve: 2, low_pass: 900, pan: 20 }
  layer { wave: Noise, ms: 40, volume: 60, low_pass: 4000, curve: 2 }
  layer { wave: Triangle, at: 560, ms: 340, freq: 130, slide: -85, slide_ms: 110, slide_curve: 3, attack: 4, sustain: 40, curve: 2 }
  layer { wave: Noise, at: 560, ms: 180, volume: 60, attack: 4, low_pass: 700, sweep: -500, resonance: 10, curve: 2 } }
```

### 9. Confirm: 고름

| | |
|---|---|
| 목적 | 골랐다. 수없이 들으므로 부드러워야 한다 |
| 파형 구성 | 세모파와 사인 |
| 레이어 | 4: 바탕, 음마다 한 옥타브 위의 사인, 둘째 음의 3배 높이(아주 작게) |
| 높이 (Pitch Envelope) | 미(660Hz)에서 55ms 뒤 시(990Hz)로 뛴다. 5도 위 |
| 크기 (Amplitude Envelope) | 두 번 부드럽게 치고 굽어 사라진다 |
| 잡음 | 없음 |
| 길이 | 190ms, 방의 되울림 0.18초(옅게) |
| 예상 인상 | 위로 열리는 '띠링' |

```
sound confirm { wave: Triangle, freq: 660, jump: 330, jump_at: 55, ms: 190, volume: 46, attack: 2, sustain: 60, curve: 2, priority: 6, reverb: Room, wet: 10
  layer { wave: Sine, ms: 55, pitch: 200, volume: 45, curve: 3 }
  layer { wave: Sine, at: 55, ms: 135, pitch: 200, volume: 55, curve: 3 }
  layer { wave: Sine, at: 55, ms: 70, pitch: 300, volume: 22, curve: 3 } }
```

### 10. Cancel: 취소

| | |
|---|---|
| 목적 | 물렀거나 안 된다. 확인의 반대로 들려야 한다 |
| 파형 구성 | 세모파, 아래를 받치는 네모파 |
| 레이어 | 3: 바탕, 한 옥타브 아래의 네모파, 둘째 음에서 반음 어긋나 부딪치는 세모파 |
| 높이 (Pitch Envelope) | 520Hz에서 55ms 뒤 340Hz쯤으로 내려뛰고(5도 아래), 320Hz까지 처진다 |
| 크기 (Amplitude Envelope) | 확인과 같은 꼴. 1.8kHz 위를 깎아 어둡다 |
| 잡음 | 없음 |
| 길이 | 200ms. 되울리지 않는다 |
| 예상 인상 | 아래로 닫히는 '두둥'. 조금 탁하다 |

```
sound cancel { wave: Triangle, freq: 520, slide: -30, jump: -170, jump_at: 55, ms: 200, volume: 52, attack: 2, sustain: 55, curve: 2, low_pass: 1800, priority: 6
  layer { wave: Square, duty: 50, ms: 200, pitch: 50, volume: 50, attack: 2, sustain: 55, curve: 2, low_pass: 700 }
  layer { at: 55, ms: 145, pitch: 106, volume: 55, attack: 2, sustain: 20, curve: 2 } }
```

## 옛 소리를 그대로 쓰려면

`preset:`을 적은 게임은 새 소리로 바뀐다(길이와 중요한 정도는 같다). 옛것이 좋으면 아래의 줄로 바꾼다. 층도 새 값도 없는 소리는 옛 합성기가 만들어, 표본 하나까지 옛것과 같다. 이것도 시험이 확인한다.

```
sound pickup { wave: Square, freq: 620, slide: 560, ms: 120, volume: 30, sustain: 25, attack: 2 }
sound coin { wave: Square, freq: 988, jump: 331, jump_at: 70, ms: 420, volume: 28, sustain: 110, attack: 2 }
sound jump { wave: Square, duty: 35, freq: 240, slide: 430, ms: 190, volume: 32, sustain: 40, low_pass: 5000, attack: 2 }
sound hit { wave: Saw, noise: 65, freq: 480, slide: -400, ms: 140, volume: 60, sustain: 15, low_pass: 6000, attack: 2 }
sound explosion { wave: Saw, noise: 100, freq: 2400, slide: -2250, ms: 800, volume: 85, attack: 4, sustain: 90, low_pass: 2600, priority: 7 }
sound laser { wave: Square, duty: 25, freq: 1700, slide: -1450, ms: 210, volume: 40, sustain: 20, high_pass: 200, attack: 2 }
sound powerup { wave: Square, freq: 360, slide: 720, vibrato: 45, vibrato_rate: 14, ms: 620, volume: 28, sustain: 260, priority: 6, attack: 2 }
sound death { wave: Saw, noise: 12, freq: 560, slide: -490, vibrato: 35, vibrato_rate: 9, ms: 900, volume: 42, sustain: 160, low_pass: 3500, priority: 8, attack: 2 }
sound confirm { wave: Triangle, freq: 660, jump: 330, jump_at: 55, ms: 190, volume: 42, sustain: 60, priority: 6, attack: 2 }
sound cancel { wave: Triangle, freq: 520, jump: -170, jump_at: 55, ms: 200, volume: 42, sustain: 60, priority: 6, attack: 2 }
```

## 지을 때의 길잡이

처음부터 짓기보다 가까운 preset을 고르고 값 한두 개를 바꾸는 편이 낫다. `freq`를 바꾸면 바탕을 따르는 층이 함께 옮겨 가고, `ms`를 바꾸면 모든 때가 같은 비율로 늘고 준다.

1. **닿는 순간, 몸통, 남는 것**의 셋으로 나눠 생각한다. 닿는 순간은 5~20ms의 잡음, 몸통은 높이가 있는 파형, 남는 것은 반짝임이나 되울림이다.
2. 두꺼운 소리는 같은 파형을 1~2% 어긋나게 겹친다(`pitch: 101`). 쇳소리는 배음에서 벗어난 높이의 사인이다(`pitch: 276`, `540`).
3. 배에 오는 소리는 150Hz에서 50Hz쯤으로 빨리 떨어지는 사인이다. 작은 스피커에서는 안 들리므로 그것에만 기대지 않는다.
4. 자주 나는 소리는 짧고, 마르고, 3kHz 위를 아낀다. `reverb`는 드문 소리에만.
5. 층을 더하면 커지는 것이 아니라 **진해진다**. 가장 큰 표본은 언제나 `volume`이 정한다.
6. 크기를 맞추지 않고 견주면 큰 쪽이 좋게 들린다. 옛것과 견줄 때는 안내에 적힌 dB 차이를 감안한다.
