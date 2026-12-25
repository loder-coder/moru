# Moru 언어

한 번에 읽도록 짧게 썼다. 여기 없는 문법은 없다.

## 원칙

- 수는 정수뿐이고 모든 저장 값에 범위가 있다. 소수가 필요하면 단위를 쪼갠다(위치를 1/16 픽셀로).
- `to` 는 언제나 끝 값을 **포함**한다. `int[0 to 3]`, `for i in 0 to 9`, `rand(1 to 6)`.
- 이름은 종류를 막론하고 전체에서 하나뿐이다. 가리기(shadowing)는 오류다.
- 재귀, while, 전역 부작용, null, 예외, 부동소수점, 암묵적 형변환이 없다. 모든 틱은 반드시 끝난다.
- 세미콜론과 줄바꿈은 의미가 없다. 주석은 `//`.

## 폴더

| 위치 | 넣는 것 |
|---|---|
| `src/*.moru` | game const enum state pool array data map palette sprite sound fn action system start draw tick |
| `spec/*.moru` | intent rule goal scenario |

## 선언

```moru
game "제목" { screen 320 240  scale 3  fps 60 }

const SPEED = 3 * 16
enum Mode { Title, Play, Over }

state {                                  // 전역 상태. 모두 초깃값이 있다
  mode: Mode = Mode.Title
  hp: int[0 to 3] = 3
  score: int[0 to 999] = 0
  wait: int[0 to 60] = 0
  left: bool = false
}

pool foes[16] { x: int[0 to 304]  y: int[-16 to 240] }   // 최대 16개까지 살아 있는 원소
array board[200]: int[0 to 7] = 0        // 바뀌는 배열. 초깃값 하나 또는 [목록]
data wave[4]: int[0 to 99] = [10, 20, 35, 50]            // 바뀌지 않는 표
map level { "#####" "#.o.#" "#####" }    // 바뀌지 않는 글자 격자. level[x, y] == '#'

palette { a: #ff8800 }                   // 스프라이트용 소문자 색 추가
sprite ship { "..W.." ".WSW." "WWWWW" }  // 글자 하나가 픽셀 하나, . 은 투명
sound hit { freq: 300, slide: -200, ms: 150, volume: 40, noise: 50 }
```

색: `#RRGGBB` 또는 이름. 스프라이트 글자는 괄호 안:
black(K) ink(I) slate(D) gray(A) white(W) red(R) orange(O) yellow(Y) lime(L) green(G) teal(T) navy(N) blue(B) sky(S) cyan(C) violet(V) pink(P) brown(U).

## 코드

```moru
fn low(y: int[-16 to 240]) -> bool = y >= 200                             // 순수한 식 하나
fn heal(h: int[0 to 3]) -> int[0 to 3] requires h > 0 ensures result >= h = min(h + 1, 3)

action hurt_player(n: int[1 to 3]) requires mode == Mode.Play {           // 상태를 바꾸는 묶음
  hp = max(hp - n, 0)
  if hp == 0 { mode = Mode.Over }
}

system begin when mode != Mode.Play and pressed(Key.Start) writes mode, hp, foes {
  mode = Mode.Play
  hp = 3
  clear foes
}

system arrive when mode == Mode.Play writes foes, wait, random {          // 매 틱 한 번
  if wait > 0 {
    wait -= 1
  } else {
    wait = 60
    spawn foes { x: rand(0 to 304), y: -16 } else { }
  }
}

system fall when mode == Mode.Play writes foes, hp, mode, score {
  for f in foes {
    if low(f.y) {
      kill f
      if mode == Mode.Play { do hurt_player(1) }      // 앞의 적 때문에 이미 끝났을 수 있다
    } else {
      f.y += 2
    }
  }
  score = min(score + 1, 999)
}

start { wait = 30 }                      // 처음 한 번 (없어도 됨)
tick { begin arrive fall }               // 모든 system을 실행 순서대로 정확히 한 번씩

draw {
  background(#black)
  for f in foes { image(ship, f.x, f.y) }
  text(4, 4, #white, "체력 {hp}")
}
```

`writes` 에는 그 system이(부르는 action까지 포함해) 바꾸는 state/pool/array 이름을 **정확히** 적는다. rand를 쓰면 `random` 도 적는다. 틀리면 E020의 hint가 맞는 목록을 준다.

### 문장

| 문장 | 뜻 |
|---|---|
| `let a = 식` / `var a: int[0 to 9] = 식` | 못 바꾸는 / 바꿀 수 있는 지역 이름 |
| `x = 식` `x += 식` `x -= 식` | 대상: state, var, 원소 필드, array 칸 |
| `if c { } else if c { } else { }` | |
| `match mode { Mode.A => { } Mode.B, Mode.C => { } }` | enum만. 모든 갈래를 적는다 |
| `for f in foes { }` | 살아 있는 원소마다 |
| `for i in 0 to 9 { }` | |
| `for ... keep 조건 { }` | 반복 전과 매 바퀴 끝에 참인 조건 (증명에 필요할 때만) |
| `spawn foes { x: 1, y: 2 } else { }` | 모든 필드를 적는다. else는 풀이 가득 찼을 때 |
| `kill f` / `clear foes` / `fill board = 0` | 원소 제거 / 풀 비우기 / 배열 채우기 |
| `do 이름(인자)` / `play 소리` | |
| `assert 식` | 증명하고, 뒤에서 사실로 쓴다 |
| `assume 식 "이유"` | 증명 없이 믿는다. 보고서에 공개된다. 되도록 쓰지 않는다 |

### 식

- `+ - * / %` (`/` 는 내림, 나누는 수는 1 이상이어야 함) · `== != < <= > >=` (이어 쓰기 불가) · `not and or implies` (단락 평가) · `if c then a else b`
- `abs(x) min(a,b) max(a,b) clamp(x,lo,hi)` · `overlap(ax,ay,aw,ah, bx,by,bw,bh)` 두 사각형이 겹치는가
- `rand(lo to hi)`: system/action/start의 let, 대입, spawn 값에서만
- `count(foes)` · `any(f in foes: 조건)` · `len(배열)` · `width(맵 또는 스프라이트)` `height(..)`
- 원소: `f.필드`, `f.alive`, `f.id`(자리 번호. 같은 풀끼리 비교할 때 `a.id != b.id`)
- 입력(system/action/draw에서만): `held(Key.Left)` 누르고 있음, `pressed(Key.A)` 이번 틱에 새로 누름, `mouse_x mouse_y`
- 키: Left Right Up Down, A(Z/Space), B(X), Start(Enter), Select(Shift), Click(마우스 왼쪽)

### 그리기 (draw 안에서만, 상태를 못 바꾼다)

`background(색)` `rect(x,y,w,h,색)` `frame(x,y,w,h,색)` `circle(x,y,r,색)` `line(x1,y1,x2,y2,색)` `image(스프라이트,x,y)` `image(스프라이트,x,y,좌우반전)` `text(x,y,색,"점수 {score}")` `text(x,y,색,"..",크기)` `centered(y,색,"..",크기)`. 글자 높이는 약 12픽셀, 한글 폭은 12픽셀. 뒤에 그린 것이 위에 온다.

## 명세

```moru
intent LIFE "체력이 0이 되면 바로 끝난다"                  // 사용자의 말을 그대로
intent FUN "타격감이 좋다" manual                          // 기계가 판단할 수 없는 것만

rule dead_is_over for LIFE: always hp == 0 implies mode == Mode.Over
rule score_grows for LIFE: step score >= old(score) or old(mode) != Mode.Play
rule foes_on_screen for LIFE: each f in foes: f.y <= 240

goal can_lose for LIFE: reach mode == Mode.Over within 3600 toward 0 - hp

scenario start_game for LIFE {
  seed 7                       // 없으면 1
  press Key.Start              // 1틱 누르고 1틱 뗀다
  hold Key.Left, Key.A for 30
  mouse (100, 50)
  wait 10
  expect mode == Mode.Play and hp == 3
}
```

`within`, `for`, `wait` 의 수에는 상수식도 쓸 수 있다(`hold Key.A for 2 * RELOAD`).

| 종류 | 보증 | 방법 |
|---|---|---|
| 타입 범위, 첨자, 나눗셈, 이중 kill | 모든 입력에서 언제나 | 증명 |
| `rule always` | start 뒤와 **모든 system이 끝날 때마다** 참 | 증명 (귀납) |
| `rule step` | system 하나의 전후. `old(x)` 는 그 system 시작 때 값 | 증명 |
| `rule each` | 풀의 살아 있는 모든 원소에 대해 always | 증명 (array와 any는 못 읽음) |
| `goal reach` | 그런 상태에 닿는 입력이 실제로 있음 | 기록을 찾아 재생으로 확인 |
| `scenario` | 정해진 입력의 결과 | 실행 |

## 증명기가 아는 것과 모르는 것

- system은 하나씩 따로 증명된다. 시작 상태는 "타입 범위와 always/each 규칙을 만족하는 **임의의** 상태"다. 실제로는 불가능한 상태가 반례로 나오면 그것을 막는 always 규칙을 더한다.
- 함께 바뀌어야 하는 값(hp와 mode)은 같은 system에서 바꾼다.
- 반복은 불변식을 자동으로 찾는다: always/step/each 규칙, 값이 늘기만/줄기만 함. 그보다 복잡하면 `keep` 을 적는다.
- array의 내용은 범위만 안다(방금 쓴 칸은 안다). data와 map의 내용은 정확히 안다.
- `any(...)` 의 결과와 풀 원소들 사이의 관계는 추적하지 않는다.
- 변수끼리의 곱은 어림한다. 상수를 곱하거나 나누는 것은 정확하다.
