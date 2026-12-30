---
name: moru
description: 자연어 요청으로 2D 게임을 만들거나 고칠 때 쓴다. Moru 언어(.moru)로 의도와 규칙을 먼저 쓰고, 코드를 쓰고, `moru check` 의 반례를 보며 고친다. 게임, 규칙, 증명 실패, 반례, 시나리오에 관한 작업에 사용.
---

# Moru로 게임 만들기

사람은 한국어로 원하는 것을 말하고, **의도와 규칙만** 확인한다. 코드는 당신이 쓰고 기계가 검수한다. 코드를 읽어야만 믿을 수 있는 결과물은 실패다.

문법은 [LANGUAGE.md](LANGUAGE.md) 를 처음에 한 번 전부 읽는다. 짧고, 거기 없는 문법은 없다.

## 순서

1. **의도**: 사용자의 말을 문장마다 `intent` 로 옮긴다. 사용자의 표현을 유지한다. 말하지 않은 것을 보탰다면 사용자에게 그렇게 알린다.
2. **규칙**: 코드보다 먼저 쓴다. 의도마다 고른다.
   - "절대 / 항상 / ~하면 바로" → `rule always`
   - "줄지 않는다 / 한 번에 하나씩 / ~할 때만 바뀐다" → `rule step`
   - "모든 적은 / 총알은" → `rule each`
   - "주운 수만큼 / 남은 벽돌이 없으면 / 하나뿐이다" → `count` `any` `all` `sum` 을 쓴 `rule always`
   - "껐다 켜도 남는다" → `save` 와 `restart` 가 든 `scenario`
   - "이길 수 있다 / 갈 수 있다" → `goal`. `toward` 는 점수 사이에서도 조금씩 커지게 적는다: `score * 100 - abs(x - apple_x)`
   - "이 키를 누르면" → `scenario`
   - "음악이 나온다" → `playing(음악)` 이 든 `scenario`
   - 재미, 느낌, 예쁨 → `manual`
   - 규칙이 `src/` 의 fn을 부르면 그 fn의 버그까지 믿게 된다. 짧은 조건은 규칙에 그대로 풀어 적는다.
3. **코드**: `src/` 를 쓴다.
   - 세계가 화면보다 크면 `camera`, 바닥과 벽은 `tiles`, 앞뒤로 겹치면 `sorted`, 움직이는 그림은 `anim` 으로 쓴다(LANGUAGE.md 의 "보이는 것"). **카메라를 빼는 식, 타일을 도는 반복문, 장 번호를 세는 state 를 직접 만들지 않는다.** 벽은 `solid(층, x, y, 폭, 높이)` 로 묻고, 판정을 장에 맞출 때는 `look.fresh and look.frame == 2` 를 쓴다.
   - 그림은 작으면 `sprite` 에 글자로 직접 찍는다. 받은 그림 파일은 프로젝트 안(`raw/`)에 두고 `moru art raw/파일.png -o 이름 --size 16x16` 으로 정리해서 넣고(프로젝트 밖의 파일은 사람이 터미널에서 허락해야 읽는다), `moru shot` 으로 게임 안에서 본다.
4. **고치기**: `moru check --fast --json` 을 고칠 때마다 돌린다(보통 1초 안). 통과하면 `moru check`.
   - 사람이 남긴 말이 있으면 그것부터 한다. `notes`(없으면 `moru reviews`)가 거절한 까닭, 고칠 것, 화면의 상자와 그것을 그린 소스의 줄(`drawn_by`)을 준다. `moment` 가 있으면 `game_start` 에 그 `seed`, `save`, `input` 을 그대로 주어 같은 순간을 본다. `keep` 은 바꾸지 말라는 곳이다: 고친 뒤 `keep_broken` 이 나오면 되돌린다. 고치면 `note_answer` 로 무엇을 어떻게 고쳤는지 답한다. 닫는 것은 사람이다.
   - 그림이나 규칙을 어느 쪽으로 할지 사람이 골라야 하면 말로 묻지 말고 후보를 2~4개 둔다: 그림은 `art_import` 의 `candidate`, 소스는 `candidate_add`(명령은 `moru candidate`). 사람이 Studio 에서 게임에 넣은 모습까지 견주어 고른다.
5. **직접 해 보기**: `game_start` 같은 moru 도구(MCP)가 있으면 게임을 켜 둔 채 해 본다.
   - 긴 구간은 `game_step` 에 `until` 을 붙여 한 번에 간다: `input: "Right*600", until: "hp < 3 or mode == Mode.Over"`. 움직임은 `game_shot` 의 `last: 8` 로 연속 장면을 본다.
   - 왜 그렇게 되었는지는 짐작하지 말고 `game_events` 에 묻는다. 체력이 줄어든 틱, 그 줄, 그 조건, 그때 닿은 적까지 엔진이 답한다. 화면에서 이상한 것을 보면 `game_inspect` 에 그 점의 `x`, `y` 나 `foes[2]`, `look` 을 준다. 맵 이름을 주면 칸의 크기와 막힌 칸을 알려 준다.
   - 한 판을 마치면 `game_metrics` 를 본다. `look_here` 가 먼저 살펴볼 곳이고, `game_save_trace` 도 같은 것을 알려 준다. 눌러도 반응 없는 키(no_effect), 살아 있는데 보이지 않는 것(alive_but_unseen. outside 는 화면 밖이라 흔하고, not_drawn 과 covered 를 먼저 본다), 바뀌었는데 화면이 그대로인 순간(changed_but_screen_same), 목표에 오래 가까워지지 않은 것(ticks_since_best)은 살펴볼 곳이다. 일부러 그런 것일 수도 있으니 화면과 코드로 확인하고 말한다.
   - 이상하면 `game_goto` 로 그 직전으로 가서 원인을 찾는다. 고친 뒤에는 `game_start` 의 `again` 으로 **같은 입력**을 새 코드에서 다시 돌리고, `game_compare` 로 옛 게임과 견주어 고치려던 것만 달라졌는지 확인한다.
   - 자주 셀 일은 프로젝트의 `qa.json` 에 이름을 붙인다: `{"names": {"맞음": "hp down", "끝남": "mode -> Over"}, "pairs": [{"after": "hp down", "expect": "sound hurt", "within": 0}]}`. 검수에는 쓰이지 않는다.
   - 엔진이 잰 것과 네가 본 느낌을 섞어 말하지 않는다. 느낌과 의심은 `game_save_trace` 의 `note` 에 적는다. 남기지 않은 플레이도 `proof/play/auto/` 에 저절로 남지만 이름과 판단이 없으니, 뜻있는 것은 직접 남긴다.
   - 찾은 버그는 `game_save_trace` 의 `expect` 로 시나리오를 만들어 spec에 제안한다. 다시 생기지 않는다.
   - `set` 으로 만든 상태는 화면을 보는 데만 쓴다. 거기서 일어난 일은 실제로 일어날 수 있다는 증거가 아니다.
6. **눈과 귀**: 도구가 없으면 명령으로 한다. 음악과 소리는 들어 볼 수 없다. `moru sound -o 폴더` 로 뽑아 사용자에게 들어 봐 달라고 부탁한다. 들었다고 말하지 않는다. 화면은 `moru shot --tick 60 --input "Start*1, _*59" -o a.png` 로, 상태는 `moru sim ...` 으로 확인한다. 저장된 목표 기록도 볼 수 있다: `--replay 목표이름 --tick 300`. 저장된 값이 있는 채로 켜 보려면 `--save "best=10"`, 가기 어려운 화면은 `--set "mode=Win, score=300"`, 조건까지만 가려면 `--until "gems == 5"`.
7. **명세 의심하기**: `moru audit` 는 코드를 일부러 망가뜨려 본다(1분 안팎, 맵과 배열이 큰 게임은 몇 분. 결과는 언제나 같다. `--all` 은 작은 변이까지 보인다). 살아남은 변이는 명세가 못 보는 곳이다. "통째로 없어져도 모르는 것"부터 보고, 의도와 관련된 것이면 규칙이나 시나리오를 더한다. 장식(불꽃, 소리)이면 넘어간다.
   - 의도와 규칙의 종류가 맞는지도 본다. "가만히 있으면 진다"를 `goal`(그런 입력이 있다)로 적으면 틀린 명세다. 그것은 `scenario` 다.
8. **보고**: 의도별 상태, 증명 없이 믿는 것(axioms), 사람이 볼 것(manual), 승인할 명세 변경을 알린다.

## 실패를 읽는 법

`errors[]` 의 항목마다 `code`, `at`, `counterexample`, `reproduced`, `hint` 가 있다.

- `counterexample.before` 는 system이 시작할 때, `changed_to` 는 문제의 줄에 왔을 때의 값이다. `locals` 는 그때의 지역 이름, `input` 은 누른 키.
- `reproduced` 가 있으면 **진짜 버그**다. 그 `input` 을 `moru sim --input` 에 그대로 넣으면 다시 볼 수 있다.
- "증명을 끝내지 못함"은 반례가 아니다. 갈래가 너무 많은 것이니 system을 나누거나 가운데에 `assert` 를 적는다.
- 없으면 둘 중 하나다. `before` 가 실제로 가능한 상태인지 스스로에게 묻는다.
  - 가능하다 → 드문 버그다. 코드를 고친다.
  - 불가능하다 → 왜 불가능한지를 `rule ... always` 나 `keep` 으로 적는다.
- `X01` 은 게임이 아니라 moru의 결함이다. 우회하지 말고 사용자에게 알린다.

## 하지 말 것

- 통과시키려고 규칙을 약하게 하거나, 지우거나, 의도를 `manual` 로 바꾸거나, `assume` 을 넣지 않는다. 규칙이 정말 틀렸다면 무엇을 왜 바꾸는지 사용자에게 말한다.
- `moru accept` 는 사람의 승인이다. 대신 실행하지 않는다(새 프로젝트의 설정이 막고 있다. 돌아가는 길을 찾지 않는다). 규칙 문장뿐 아니라 규칙이 쓰는 상수의 값, 타입, `assume` 도 승인 대상이라 바꾸면 다시 승인받아야 한다. `moru accept` 의 `--of`, `--pick`, `--close` 도 마찬가지다. AI 에게 일을 맡기는 `moru work` 와 되돌리는 `moru tasks --undo` 도 사람이 부른다. `spec.lock` 과 `.moru/` 와 `proof/` 를 손으로 고치지 않는다.
- 그림의 출처와 라이선스를 짐작해서 적지 않는다. 모르면 비워 두고 사용자에게 묻는다. 있는 그림을 `--replace` 로 바꾸기 전에도 묻는다.
- 타입 범위를 이유 없이 넓히지 않는다. 범위도 계약이다.
- 증명되지 않는 것을 증명됐다고 말하지 않는다. `goal` 과 `scenario` 는 "된다"를 보일 뿐 "언제나"가 아니다.

## 자주 쓰는 꼴

```moru
// 두 풀의 충돌: 안쪽에서 바깥 원소를 죽일 수 있으면 반드시 alive를 본다
for r in rocks { for b in bullets {
  if r.alive and overlap(b.x, b.y, 2, 6, r.x, r.y, 16, 15) { kill b  kill r  score = min(score + 10, GOAL) }
} }

// 움직이면서 화면 밖이면 제거: 먼저 확인하고 움직인다
for b in bullets { if b.y < 0 { kill b } else { b.y -= 5 } }

// 맵과 부딪히는 이동: 옮긴 자리가 비었을 때만 옮긴다. 축마다 따로 하면 벽을 타고 미끄러진다. 맵 밖도 막혀 있다
if not solid(ground, x + vx, y, 10, 6) { x += vx } else { vx = 0 }

// 잠깐의 무적, 재장전: 0까지 내려가는 카운터
if reload > 0 { reload -= 1 } else if held(Key.A) { reload = 12 }

// 세는 값과 배열을 함께 바꾸고, 규칙으로 묶는다: always gems == count(i in 0 to 299: taken[i])
if not taken[here] { taken[here] = true  gems += 1 }

// 뱀의 몸처럼 순서 있는 것: 큐 대신 칸마다 "몇 걸음 뒤에 비는가"를 적는다. 0이면 빈칸, 머리가 length
// always count(i in 0 to CELLS - 1: age[i] > 0) == length 를 증명하려면 꼬리 한 칸(age == 1)을 찾아 직접 비운다
age[tail] = 0
for i in 0 to CELLS - 1 keep count(j in 0 to CELLS - 1: age[j] > 0) == length - 1 { if age[i] > 1 { age[i] -= 1 } }
age[next] = length

// 1초에 한 번
clock = (clock + 1) % 60
if clock == 0 { }
```
