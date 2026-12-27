# 애니메이션

클립의 이름과 그림만 적고 상태에 넣으면, 장을 넘기고 되풀이하고 끝을 알리는 일은 엔진이 한다. 쓰는 법은 [LANGUAGE](LANGUAGE.md#보이는-것-타일-카메라-정렬-애니메이션), 코드는 `src/check/visual.rs`의 `anim`, `advance`, `turn`, `figure`다.

**상태: 구현하고 시험함** (맨 아래 "없는 것"은 빼고)

```
anim hero when mode == Mode.Play {
  idle  = stand
  run   = [run0, run1] every 8
  slash = "hero.png" cut (0, 32, 16, 16) frames 4 every [4, 2, 2, 6] once
  back  = flip run
}
state { look: hero = hero.idle }                 // anim 의 이름이 곧 타입이다
look = if going then hero.run else hero.idle     // 매 틱 적어도 된다
if look.fresh and look.frame == 2 { .. }         // 칼이 나가는 장에 한 번
image(look, x, y)
```

## 번쩍임이 생길 수 없는 꼴

장르 시험에서 손으로 짠 애니메이션은 16틱에 한 번 선 그림이 번쩍였다. 장 번호를 게임이 세면 이런 버그가 나온다. 그래서

- **같은 클립을 다시 넣으면 이어서 돈다.** 매 틱 `look = hero.run`이라고 적어도 된다. 처음부터 다시 돌리려면 `restart look`이라고 말해야 한다.
- 다른 클립을 넣으면 첫 장, 첫 틱부터다. 앞 클립의 남은 시간이 넘어오지 않는다.
- 한 anim의 그림은 크기가 모두 같아야 한다(E013). 장이 바뀔 때 그림이 들썩이지 않는다.

## 재생은 상태다

그리기가 시각을 보고 장을 고르는 것이 아니라, 재생하는 것마다 장과 시계를 상태로 갖는다. 그래서 되감기와 재생이 언제나 같고, 판정이 장에 맞을 수 있다.

- `(animation)`이라는 system 하나가 **틱의 맨 처음에** 모든 재생을 한 틱 넘긴다. 게임의 system은 이번 틱에 보일 장을 읽는다.
- **한 틱에 많아야 한 장**이다. `speed`가 400이고 한 장이 1틱이어도 장을 건너뛰지 않는다. `look.frame == 2`를 기다리는 판정이 빠지지 않는다.
- `when`이 거짓이면 장이 멈춘다. 반짝임과 깜빡임은 멈추지 않는다. 멈춘 화면에 흰 실루엣이 남지 않게 하려는 것이다.
- 넘기는 일도 보통의 문장으로 풀려 증명기가 검사한다.

| 읽는 것 | 참인 때 |
|---|---|
| `look.frame` | 지금 장. 0부터 |
| `look.fresh` | 이번 틱에 다음 장이 되었다(처음으로 돌아온 것 포함) |
| `look.looped` | 이번 틱에 처음으로 돌아왔다 |
| `look.ended` | `once` 클립이 이번 틱에 끝났다. 한 번만 참이다 |
| `look.done` | 끝난 채로 있다 |
| `look.speed` | 퍼센트. 바꿀 수 있는 것은 이것뿐이다 |

`.speed`, `flash`, `blink`에 쓰는 칸은 소스가 그것을 쓸 때만 생긴다.

## 효과

| | 어디서 | 뜻 |
|---|---|---|
| `flash look #white for 8` | system | 8틱 동안 한 색의 실루엣 |
| `blink look for 60` | system | 60틱 동안 4틱씩 깜빡임. 반짝이는 동안은 숨지 않는다 |
| `flash #white when f.hurt > 0 { .. }` | draw | anim이 아닌 것도. 안의 모든 그리기를 한 색으로 |
| `shake:` | camera | [카메라](CAMERA_SYSTEM.md) |

## 시험이 지키는 것

| 시험 | 내용 |
|---|---|
| `playback_matches_a_ledger` | 무작위 클립과 조작을 따로 셈한 장부와 틱마다 견준다. 장, 시계, 소식 전부 |
| `speed_scales_time_and_never_skips_a_frame` | 빠르기 0~400에서 걸리는 시간이 맞고, 모든 장을 거친다 |
| `every_element_plays_on_its_own` | 풀의 원소마다 따로 돈다 |
| `pausing_and_effects`, `a_flash_is_never_hidden_by_a_blink` | 멈춤, 반짝임, 깜빡임의 틱 수 |
| `strips_from_a_picture` | PNG를 잘라 쓰기, 뒤집기 |

## AI가 묻는 법

`game_inspect look`이 지금 장, 장마다의 틱, 끝났는지, 화면의 어디에 있는지(가려졌거나 숨었으면 그렇다고)를 답한다. `game_metrics`는 풀의 원소처럼 `look`도 언제 보이지 않았는지 센다.

## 없는 것

클립에서 클립으로 저절로 넘어가기(`look.ended`를 보고 게임이 넣는다), 여러 부위를 겹친 캐릭터, 뼈대, 트윈, 배열과 `save`에 재생 넣기(E014), 편집기의 미리보기.
