# Moru 언어

한 번에 읽도록 짧게 썼다. 여기 없는 문법은 없다.

## 원칙

- 수는 정수뿐이고 모든 저장 값에 범위가 있다. 소수가 필요하면 단위를 쪼갠다(위치를 1/16 픽셀로).
- `to` 는 언제나 끝 값을 **포함**한다. `int[0 to 3]`, `for i in 0 to 9`, `rand(1 to 6)`.
- 이름은 종류를 막론하고 전체에서 하나뿐이다. 가리기(shadowing)는 오류다. 지역 이름(매개변수, let, var, 도는 변수)은 그 안에서만 살므로 다른 fn이나 system에서 또 써도 되지만, 전역 이름과 같을 수는 없다.
- 예약어는 이름으로 쓸 수 없다: 선언과 문장에 나오는 낱말 전부, 특히 `to in any old when play music save start draw tick data map` 과 그리기 명령.
- 새 낱말 `tiles camera anim mixer sorted depth layer flash blink blend restart solid join with bounded seed` 는 예약어가 아니다. 제자리에서만 뜻을 갖는다.
- 재귀, while, 전역 부작용, null, 예외, 부동소수점, 암묵적 형변환이 없다. 모든 틱은 반드시 끝난다.
- 세미콜론과 줄바꿈은 의미가 없다. 주석은 `//`.

## 폴더

| 위치 | 넣는 것 |
|---|---|
| `src/*.moru` | game const enum state save pool array data map tiles camera anim palette sprite sound music mixer fn action system start draw tick |
| `spec/*.moru` | intent rule goal scenario |
| `art/*.png` | 그림 파일 (없어도 됨) |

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

save { best: int[0 to 999] = 0 }         // state와 같지만 게임을 꺼도 남는다

pool foes[16] { x: int[0 to 304]  y: int[-16 to 240] }   // 최대 16개까지 살아 있는 원소
array board[200]: int[0 to 7] = 0        // 바뀌는 배열. 초깃값 하나 또는 [목록]
data wave[4]: int[0 to 99] = [10, 20, 35, 50]            // 바뀌지 않는 표
map level { "#####" "#.o.#" "#####" }    // 바뀌지 않는 글자 격자. level[x, y] == '#'

palette { a: #ff8800 }                   // 스프라이트용 소문자 색 추가
sprite ship { "..W.." ".WSW." "WWWWW" }  // 글자 하나가 픽셀 하나, . 은 투명
sound hit { preset: Hit }                // 준비된 효과음 열 가지. 아래 [소리]
sound zap { freq: 300, slide: -200, ms: 150, volume: 40, noise: 50 }
music theme {                            // 되풀이되는 배경 음악. 칸 하나가 16분음표
  tempo: 110
  volume: 25
  square:   "C4 - E4 . | G4 - - -"       // 음(옥타브 1~8, C#4 Bb3), - 이어 가기, . 쉼
  triangle: "C2 - - - | G2 - - -"        // 줄: square pulse triangle drum. 짧은 줄은 되풀이된다
  drum:     "k . h . | s . h h"          // k 킥, s 스네어, h 하이햇
}
```

`sprite boss = "boss.png"` 는 `art/boss.png` 를 그대로 쓴다. `sprite walk = "hero.png" cut (16, 0, 16, 16)` 은 그 그림에서 (x, y, 폭, 높이)만 잘라 쓴다. 점마다의 투명도도 그대로 쓴다: 비치는 그림자, 빛무리, 연기는 PNG에 그려 넣거나 `blend` 로 그린다([섞기](#섞기-비치는-것과-빛)).

이미지 생성기의 "도트 느낌" 그림은 그대로 쓰지 말고 정리해서 넣는다: `moru art raw/hero.png -o hero --size 16x16 --colors 12 --source "어디서" --license "무엇"`. 격자를 찾아 진짜 도트로 줄이고 배경을 지워 `art/hero.png` 로 만들며, 출처를 `art/assets.json` 에 적는다. 칸을 잘못 찾으면 `--cell 32`(원본에서 도트 하나의 크기), 정한 색만 쓰려면 `--palette "#1a1528,#f3c7a1"`, 배경은 `--key none` 또는 `--key "#00ff00"`. `moru art` 만 치면 `art/` 전체를 검사한다.

`save` 의 값은 켤 때 **범위 안의 무엇이든** 될 수 있다고 보고 증명한다(저장 파일은 옛 버전이 남긴 것일 수도 있다). 그래서 `always best >= score` 는 되지만 `always best == score` 는 start에서 깨진다. 파일의 값이 범위 밖이면 초깃값으로 시작한다. 저장은 저절로 된다.

색: `#RRGGBB` 또는 이름. 스프라이트 글자는 괄호 안:
black(K) ink(I) slate(D) gray(A) white(W) red(R) orange(O) yellow(Y) lime(L) green(G) teal(T) navy(N) blue(B) sky(S) cyan(C) violet(V) pink(P) brown(U).

## 코드

```moru
fn low(y: int[-16 to 240]) -> bool = y >= 200                             // 순수한 식 하나
fn heal(h: int[0 to 3]) -> int[0 to 3] requires h > 0 ensures result >= h = min(h + 1, 3)

action hurt_player(n: int[1 to 3]) requires mode == Mode.Play {           // 상태를 바꾸는 묶음
  hp = max(hp - n, 0)                                                     // ensures는 fn에만 있다. 여기서는 assert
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

system fall when mode == Mode.Play writes foes, hp, mode, score, best {
  for f in foes {
    if low(f.y) {
      kill f
      if mode == Mode.Play { do hurt_player(1) }      // 앞의 적 때문에 이미 끝났을 수 있다
    } else {
      f.y += 2
    }
  }
  score = min(score + 1, 999)
  best = max(best, score)
}

system band {                            // 아무 상태도 바꾸지 않으면 writes 를 쓰지 않는다
  if mode == Mode.Play { play theme } else { stop music }
}

start { wait = 30 }                      // 처음 한 번 (없어도 됨)
tick { begin arrive fall band }             // 모든 system을 실행 순서대로 정확히 한 번씩

draw {
  background(#black)
  for f in foes { image(ship, f.x, f.y) }
  text(4, 4, #white, "체력 {hp}  최고 {best}")
}
```

`writes` 에는 그 system이(부르는 action까지 포함해) 바꾸는 state/pool/array 이름을 **정확히** 적는다. rand를 쓰면 `random` 도 적는다. 틀리면 E020의 hint가 맞는 목록을 준다.

### 문장

| 문장 | 뜻 |
|---|---|
| `let a = 식` / `var a: int[0 to 9] = 식` | 못 바꾸는 / 바꿀 수 있는 지역 이름. var에는 타입이 꼭 있어야 한다 |
| `x = 식` `x += 식` `x -= 식` | 대상: state, var, 원소 필드, array 칸 |
| `if c { } else if c { } else { }` | |
| `match mode { Mode.A => { } Mode.B, Mode.C => { } }` | enum만. 모든 갈래를 적는다 |
| `for f in foes { }` | 살아 있는 원소마다 |
| `for i in 0 to 9 { }` | |
| `for ... keep 조건 { }` | 반복 전과 매 바퀴 끝에 참인 조건 (증명에 필요할 때만). 도는 변수는 못 쓴다 |
| `spawn foes { x: 1, y: 2 } else { }` | 모든 필드를 적는다. else는 풀이 가득 찼을 때 |
| `kill f` / `clear foes` / `fill board = 0` | 원소 제거 / 풀 비우기 / 배열 채우기 |
| `do 이름(인자)` / `play 소리` | |
| `play 소리 pan 식` | 들리는 자리: 왼쪽 -100 ~ 오른쪽 100. 벗어날 수 있으면 검수가 거절한다 |
| `play 음악` / `stop music` | 배경 음악을 바꾼다 / 끈다. 이미 나오는 음악이면 그대로 이어진다 |
| `restart look` / `flash look #white for 8` / `blink look for 60` | 애니메이션을 처음부터 / 한 색으로 반짝임 / 깜빡임 ([보이는 것](#보이는-것-타일-카메라-정렬-애니메이션)) |
| `assert 식` | 증명하고, 뒤에서 사실로 쓴다 |
| `assume 식 "이유"` | 증명 없이 믿는다. 보고서에 공개된다. 되도록 쓰지 않는다 |

### 식

- `+ - * / %` (`/` 는 내림, 나누는 수는 1 이상이어야 함) · `== != < <= > >=` (이어 쓰기 불가) · `not and or implies` (단락 평가) · `if c then a else b`
- `abs(x) min(a,b) max(a,b) clamp(x,lo,hi)` · `overlap(ax,ay,aw,ah, bx,by,bw,bh)` 두 사각형이 겹치는가
- `rand(lo to hi)`: system/action/start의 let, var, 대입, spawn 값에서만
- 모아 세기: `count(f in foes: 조건)` `any(..)` `all(..)` `sum(f in foes: 정수식)`. 배열은 첨자로: `count(i in 0 to len(board) - 1: board[i] > 0)`. 범위의 끝은 상수. `count(foes)` 는 살아 있는 수
- `len(배열)` · `width(맵 또는 스프라이트)` `height(..)`
- 원소: `f.필드`, `f.alive`, `f.id`(자리 번호. 같은 풀끼리 비교할 때 `a.id != b.id`)
- 입력(system/action/draw에서만): `held(Key.Left)` 누르고 있음, `pressed(Key.A)` 이번 틱에 새로 누름, `mouse_x mouse_y`
- 키: Left Right Up Down, A(Z/Space), B(X), Start(Enter), Select(Shift), Click(마우스 왼쪽). 게임패드도 저절로 된다: 십자키와 왼쪽 스틱, A → A, B·X → B, Start, Back → Select

### 그리기 (draw 안에서만, 상태를 못 바꾼다)

`background(색)` `rect(x,y,w,h,색)` `frame(x,y,w,h,색)` `circle(x,y,r,색)` `line(x1,y1,x2,y2,색)` `image(스프라이트,x,y)` `image(스프라이트,x,y,좌우반전)` `text(x,y,색,"점수 {score}")` `text(x,y,색,"..",크기)` `centered(y,색,"..",크기)`. 글자 높이는 약 12픽셀, 한글 폭은 12픽셀. 뒤에 그린 것이 위에 온다. 타일, 카메라, 앞뒤 정렬, 애니메이션, 비치는 것은 바로 아래에 있다.

## 보이는 것: 타일, 카메라, 정렬, 애니메이션

세계가 화면보다 크거나, 앞뒤로 겹치거나, 움직이는 그림이 있으면 이것을 쓴다. **직접 짜지 않는다**: 반복문으로 타일을 그리거나, 좌표에서 카메라를 빼거나, 줄마다 앞뒤를 가리거나, 장 번호를 세지 않는다. 아래는 하나의 게임이다.

```moru 보이는 것
game "숲" { screen 160 120 }
map level { "################" "#....T.........#" "#..............#" "#.......T......#" "#..............#" "#...T......T...#" "#..............#" "#..............#" "#.........T....#" "################" }
sprite rock { "DDDD" "DAAD" "DAAD" "DDDD" }
sprite tree { ".GGGG." "GGGGGG" "GGGGGG" ".GGGG." "..UU.." "..UU.." }
sprite stand { "PPPP" "RRRR" "NNNN" "N..N" }
sprite step { "PPPP" "RRRR" "NNNN" ".NN." }
sprite dust0 { ".A" "A." }
sprite dust1 { "A." ".A" }

// 글자마다 그림. solid 는 막힌 칸, [a, b] 는 바둑판처럼 번갈아. 안 적은 글자는 빈 칸
tiles ground = level size 16 { '#' = rock solid  'T', '.' = [#30503a, #2c4a36] }
tiles trees = level size 16 { 'T' = tree solid }

// 클립 이름 = 그림들. every 는 한 장이 머무는 틱(없으면 8), once 는 한 번만, flip 은 좌우로 뒤집은 것
anim hero when mode == Mode.Play {          // when 이 거짓인 동안 멈춘다 (없어도 됨)
  idle = stand
  right = [stand, step] every 8
  left = flip right
}
anim puff { rise = [dust0, dust1] every [4, 6] once }

enum Mode { Play, Stop }
state { mode: Mode = Mode.Play  x: int[0 to 252] = 40  y: int[0 to 156] = 40  hp: int[0 to 3] = 3  look: hero = hero.idle }
pool puffs[8] { x: int[0 to 252]  y: int[0 to 156]  look: puff }

// 따라갈 세계의 점. follow 만 있으면 된다
camera view { follow: (x + 2, y + 2)  bounds: (0, 0, 256, 160)  ease: 4 }

fn free(px: int[-1 to 253], py: int[-1 to 157]) -> bool = not solid(ground, px, py, 4, 4) and not solid(trees, px, py, 4, 4)

system walk when mode == Mode.Play writes x, y, look, puffs {
  let l = held(Key.Left)
  let r = held(Key.Right)
  if l and free(x - 1, y) { x -= 1 }
  if r and free(x + 1, y) { x += 1 }
  if held(Key.Up) and free(x, y - 1) { y -= 1 }
  if held(Key.Down) and free(x, y + 1) { y += 1 }
  look = if r then hero.right else if l then hero.left else hero.idle     // 매 틱 적어도 같은 클립이면 이어진다
  if look.fresh and look.frame == 1 { spawn puffs { x: x, y: y, look: puff.rise } else { } }   // 발을 디딘 틱
}
system hurt when mode == Mode.Play and pressed(Key.B) writes hp, look, mode {
  hp = max(hp - 1, 0)
  flash look #white for 6        // 6틱 동안 흰 실루엣
  blink look for 30              // 30틱 동안 깜빡임
  if hp == 0 { mode = Mode.Stop }
}
system fade writes puffs { for p in puffs { if p.look.ended { kill p } } }
tick { walk hurt fade }

draw {
  in view by 1/2 { circle(80, 40, 30, #teal) }     // 절반만 움직이는 먼 배경
  in view {                      // 이 안은 세계의 좌표. 카메라가 저절로 빠진다
    tiles(ground)
    sorted {                     // 발밑(그림의 아래 끝)이 아래에 있는 것이 앞에 온다
      tiles(trees)
      image(look, x, y)
      layer -1 { for p in puffs { image(p.look, p.x, p.y) } }     // 층이 먼저, 그 안에서 깊이
    }
  }
  text(4, 4, #white, "체력 {hp}")   // 밖은 화면의 좌표
}
```

| 선언 | 꼴 |
|---|---|
| `tiles 이름 = 맵 size 16 { 글자 = 그림 }` | `size (w, h)` 도 된다. 그림은 스프라이트나 색, `solid` 만 적어도 된다. 칸보다 큰 그림은 칸의 아래 가운데에 맞춘다 |
| `tiles 이름 = 배열 wide 10 size 8 { 1 = red }` | array 나 data 를 한 줄 10칸으로 본다. 게임이 배열을 바꾸면 화면도 바뀐다 |
| `글자 = 애니메이션.클립` | 움직이는 타일(물, 횃불). 그 클립의 칸은 어디에 있든 같은 장을 보인다. 되감아도 같은 틱이면 같은 장이고, `when` 으로 멈춘다. `once` 인 클립은 안 된다 |
| `글자 = join [홀로, 세로, 가로, 가득]` | 이어지는 지형(벽, 물, 길). 엔진이 이웃을 보고 그림을 고른다. 아래 [이어지는 타일] |
| `글자 = [a, b, c] seed 7` | 칸마다 셋 가운데 하나를 흩뿌린다. 씨앗과 자리로만 정해져서 언제나 같다 |
| `tiles 이름 = 맵 right (16, 8) down (-16, 8) { .. }` | 마름모(쿼터뷰): 맵에서 오른쪽, 아래로 한 칸 갈 때의 화면 거리. 이때는 색과 `solid` 를 못 쓴다. 부딪힘은 맵의 글자로 판단한다 |
| `camera 이름 { follow: (x, y) .. }` | 아래 표 |
| `anim 이름 { 클립 = .. }` | 그림 하나, `[a, b]`, `flip 앞의클립`, `"hero.png" cut (x, y, w, h) frames 4`(가로로 이어진 네 장). 뒤에 `every 8` 또는 `every [4, 2, 6]`, `once`. 한 anim 의 그림은 크기가 모두 같다 |

| 카메라 | 뜻 (`follow` 말고는 없어도 됨) |
|---|---|
| `follow: (x, y)` | 따라갈 세계의 점. 화면의 가운데에 온다. 다른 자리에 두려면 `at: (40, 60)` |
| `bounds: (x, y, 폭, 높이)` | 이 밖을 비추지 않는다. 화면보다 작은 세계는 가운데에 온다 |
| `dead: (24, 16)` | 이 크기의 네모 안에서 움직이면 따라가지 않는다 |
| `ease: 8` / `speed: 2` | 틱마다 남은 거리의 1/8만큼 / 한 틱에 2점까지. 둘 다 `(가로, 세로)` 도 된다 |
| `snap: 조건` | 참인 틱에는 바로 그 자리로 (순간이동, 방 바꾸기) |
| `shake: 점` | 이만큼 흔들린다(0~64). 줄어드는 값을 준다: `shake: max(safe - 48, 0) / 4`. 세계의 끝에서는 흔들리는 만큼 밖이 보일 수 있다 |
| `window: (x, y, 폭, 높이)` | 화면의 이 자리에만 그린다. 카메라를 둘 두면 화면을 나눌 수 있다 |

- 카메라는 모든 system 이 끝난 뒤에 움직인다. 화면 왼쪽 위의 세계 좌표는 `view.x`, `view.y` 로 system 과 draw 에서 읽는다(마우스가 가리키는 곳은 `mouse_x + view.x`). 바꿀 수 없고, fn 과 규칙에서는 읽지 못한다.
- `solid(층, x, y)`, `solid(층, x, y, 폭, 높이)`: 세계의 그 점이나 네모가 막힌 칸에 닿는가. 맵 밖은 막혀 있어서 따로 경계를 볼 필요가 없다. 폭과 높이는 상수. 맵을 고치면 그림과 벽이 함께 바뀐다. `width(층)`, `height(층)` 은 세계의 크기(점).
- `sorted` 안에서 깊이는 저절로 그림의 아래 끝이다. 발이 아래 끝이 아니면 `depth y + 6 { image(..) }`. 깊이까지 같으면 나중에 그린 것이 앞이다. `layer`, `depth` 는 `sorted` 안에서만 쓴다.
- anim 의 이름은 타입이다. state 와 풀의 필드가 가질 수 있고, `image(look, x, y)` 로 그린다. 켜진 뒤로는 저절로 돈다. 다른 클립을 넣으면 처음부터, 같은 클립이면 이어서 돈다.
- 재생에서 읽는 것: `look.frame`(0부터), `look.fresh`(이번 틱에 다음 장이 됨), `look.looped`(처음으로 돌아옴), `look.ended`(이번 틱에 끝남), `look.done`(끝난 채로 있음). 칼이 나가는 장에 한 번만 때리려면 `if look == hero.slash and look.fresh and look.frame == 2`. 장을 건너뛰는 일은 없다. 클립을 바꾼 틱의 첫 장은 `fresh` 가 아니다.
- `restart look` 은 같은 클립을 처음부터, `look.speed = 50` 은 절반의 빠르기(0~400).
- anim 이 아닌 것의 반짝임은 draw 에서 `flash #white when f.hurt > 0 { image(slime, f.x, f.y) }`.

### 이어지는 타일 (join)

이웃을 직접 세지 않는다. 그림만 주면 칸마다 이웃을 보고 고르고, 배열이 바뀌면 화면도 저절로 바뀐다.

| 그림의 수 | 뜻 |
|---|---|
| 4 | `[홀로, 세로, 가로, 가득]`. 엔진이 칸을 네 귀퉁이로 잘라, 이어진 쪽에 맞는 그림의 귀퉁이를 붙인다. `홀로` 는 사방이 끝난 섬, `세로` 는 위아래로 이어져 왼쪽과 오른쪽 끝만 보이는 것, `가로` 는 그 반대, `가득` 은 끝이 없는 것 |
| 5 | 위의 넷 + `안쪽 모서리`. 옆은 둘 다 이어졌는데 대각선이 끊긴 귀퉁이에 쓴다. 모양이 모두 47가지 나온다. **보통 이것을 쓴다** |
| 16 | 직접 그린 열여섯 장. 차례는 이어진 쪽을 더한 수: 북 1, 동 2, 남 4, 서 8 |

- 그림들은 크기가 모두 같다. 그림 대신 클립을 적으면(`join [water.alone, water.tall, ..]`) 이어지면서 움직인다. 클립들은 장 수와 빠르기가 같아야 한다.
- `with 'D'`, `with ['D', '+']`: 다른 글자와도 이어진다(벽과 문). 뒤에 `bounded` 를 적으면 맵의 끝에서 이어지지 않는다(안 적으면 맵 밖으로도 이어진 것으로 본다). 차례는 `join [..] with 'D' bounded solid`.
- 풀, 물, 절벽, 길을 층으로 겹치려면 같은 맵에서 `tiles` 를 여럿 만들어 차례로 그린다. 위층 그림의 가장자리를 투명하게 두면 아래층이 보인다.

### 섞기: 비치는 것과 빛

`blend Alpha 40 { .. }` 안의 것은 40%의 진하기로, `blend Additive { .. }` 안의 것은 빛처럼 더해져 밝아진다. `blend Additive 60 { .. }` 처럼 세기를 줄 수 있고 안 적으면 100이다. 세기는 0~100의 식이며, 벗어날 수 있으면 검수가 거절한다. 겹쳐 쓰면 세기는 곱해지고 방식은 안쪽을 따른다. 그림자는 `blend Alpha 40 { circle(..) }`, 빛과 폭발은 `Additive`, 화면 어둡게 하기는 `blend Alpha 60 { rect(0, 0, 320, 240, #black) }`. 비치는 것이 여럿이면 그린 차례대로 섞인다. 보이는 것일 뿐이라 상태와 규칙에는 영향이 없다.

## 소리

`sound 이름 { preset: Coin }` 이면 된다. 소리 하나가 하는 일에 맞는 것을 고르고, 다르게 하고 싶은 값만 덧붙인다: `sound ruby { preset: Coin, freq: 1300, volume: 60 }`.

`Pickup` 줍기 · `Coin` 동전(두 음) · `Jump` 뛰기 · `Hit` 맞음 · `Explosion` 폭발 · `Laser` 쏘기 · `Powerup` 강해짐, 이김 · `Death` 죽음 · `Confirm` 고름 · `Cancel` 취소

| 값 | 범위 | 뜻 |
|---|---|---|
| `freq` `slide` | 20~8000, -8000~8000 | 시작하는 높이(Hz), 끝날 때까지 바뀌는 만큼 |
| `ms` `attack` `sustain` | 5~3000, 0~3000 | 길이, 커지는 동안, 다 커진 채로 있는 동안. 나머지는 줄어든다. preset 의 `ms` 만 바꾸면 나머지 때도 같은 비율로 바뀐다 |
| `decay` `level` `curve` | 0~3000, 0~100, 1~8 | 다 커진 뒤 `level`% 로 내려가는 동안(그 크기로 `sustain` 동안 머문다), 줄어드는 모양(1 곧게, 클수록 처음에 빨리) |
| `slide_ms` `slide_curve` | 0~3000, 1~8 | 높이가 바뀌는 동안(안 적으면 끝까지), 굽은 정도 |
| `volume` `noise` | 0~100 | 크기, 섞이는 잡음 |
| `wave` `duty` | `Square Triangle Saw Sine Noise`, 5~95 | 파형, 네모파의 폭(%) |
| `jump` `jump_at` | -8000~8000, 0~3000 | `jump_at` 밀리초에 이만큼 높이가 뛴다(동전의 두 번째 음) |
| `vibrato` `vibrato_rate` | 0~2000, 1~50 | 떨리는 폭(Hz), 1초에 떨리는 수 |
| `low_pass` `high_pass` | 0~20000 | 이보다 높은 / 낮은 소리를 깎는다. 0이면 안 깎는다 |
| `sweep` `resonance` | -20000~20000, 0~100 | `low_pass` 가 끝까지 바뀌는 만큼, 그 자리를 세우는 정도 |
| `grain` `seed` | 0~400, 0~65535 | 1초에 튀는 알갱이의 수(파편, 불티), 잡음의 씨앗 |
| `pan` | -100~100 | 왼쪽 ~ 오른쪽 |
| `reverb` `wet` | `Dry Room Hall Cave Echo`, 0~100 (30) | 울리는 곳(없음, 방, 홀, 동굴, 메아리)과 세기 |
| `priority` | 0~9 (5) | 자리가 모자랄 때 남는 차례 |

- `layer { .. }`: 겹치는 층. `sound clang { preset: Hit  layer { wave: Sine, pitch: 540, ms: 90, volume: 60 } }`. 바탕 말고 일곱까지이고 preset 의 층(둘~여섯)도 센다. 위의 값에 `at`(시작하는 ms), `pitch`(바탕 높이의 %, 10~1000), `volume`(바탕이 100, 0~200)을 더해 쓴다. 안 적으면 높이와 파형은 바탕을 따르고 끝까지 울린다. `preset reverb wet priority` 는 소리 전체의 것이라 층에 적지 못한다. 층을 더해도 소리의 크기는 `volume` 그대로다.
- 층이 있는 preset 에 적은 `attack` `low_pass` `high_pass` 는 층까지 합친 소리 전체에 걸리고, `freq` 를 적으면 층의 높이도 따라간다(`Explosion` 과 `Death` 의 낮은 쿵만 그대로다). 옛 preset 소리(층이 없던 것)가 좋으면 `docs/SOUND_DESIGN_GUIDE.md` 의 숫자를 그대로 적는다.
- `play boom pan (foe.x - 160) * 100 / 160`: 소리가 나는 쪽. 스피커가 하나이면 자리와 상관없이 같은 소리다. 잦은 소리에는 `reverb` 를 쓰지 않는다(겹치면 흐려진다).
- 효과음은 여덟까지 함께 울리고, 같은 소리는 셋까지다. 모자라면 덜 중요한 것(`priority`), 그다음 오래된 것이 자리를 내준다. 더 중요한 것만 울리고 있으면 새 소리가 나지 않는다. 총알처럼 잦은 소리는 `priority` 를 낮추고, 놓치면 안 되는 소리(죽음, 이김)는 높인다.
- `mixer { master: 식  music: 식  sfx: 식 }`: 음량(0~100). 적지 않은 것은 100. 상태로 적으면 게임이 음량을 정한다. 음악은 `master x music`, 효과음은 `master x sfx`. 바꿔도 음악은 처음부터 다시 나오지 않는다. 효과음과 음악의 `volume` 은 만든 이가 정한 소리끼리의 크기이고, `mixer` 는 게임 중에 바뀌는 크기다.
- `play` 와 `mixer` 는 규칙이나 상태를 바꾸지 못한다. 소리 장치가 없어도 게임은 똑같이 돈다.
- 만든 소리는 `moru sound -o 폴더` 로 wav 파일로 뽑아 사람에게 들려준다. **AI는 듣지 못한다**: 길이, 크기, 높이, 언제 울렸는지는 도구가 재지만 듣기 좋은지는 사람이 정한다.

아래는 이어지는 연못, 움직이는 물, 그림자, 빛, 소리, 음량이 모두 있는 하나의 게임이다.

```moru 소리와 빛
game "연못" { screen 96 64 }
map yard { "~~~~~~" "~....~" "~....~" "~~...~" }
sprite lone { ".BB." "BSSB" "BSSB" ".BB." }
sprite tall { "BSSB" "BSSB" "BSSB" "BSSB" }
sprite wide { "BBBB" "SSSS" "SSSS" "BBBB" }
sprite full { "SSSS" "SSSS" "SSSS" "SSSS" }
sprite nook { "BSSB" "SSSS" "SSSS" "BSSB" }
sprite grass0 { "GGGG" "GGGG" "GGGG" "GGGG" }
sprite grass1 { "GGGG" "GLGG" "GGGG" "GGGG" }
sprite torch0 { ".O.." ".Y.." ".U.." ".U.." }
sprite torch1 { "..O." ".Y.." ".U.." ".U.." }
sprite gem { ".C." "CWC" ".C." }
anim fire { burn = [torch0, torch1] every 10 }

tiles pond = yard size 16 {
  '~' = join [lone, tall, wide, full, nook] solid      // 이웃을 보고 저절로 이어진다
  '.' = [grass0, grass0, grass1] seed 5                // 흩뿌린 풀. 언제나 같은 자리
}

state { x: int[16 to 72] = 30  taken: bool = false  glow: int[0 to 60] = 0  loud: int[0 to 5] = 3  torch: fire = fire.burn }
sound pick { preset: Coin }
sound step { preset: Hit, volume: 15, ms: 60, priority: 1 }
music calm { tempo: 90, volume: 30  triangle: "C3 - E3 - | G3 - E3 -" }
mixer { music: loud * 20 }                             // 위아래 키로 음악만 줄이고 키운다

start { play calm }
system walk writes x, taken, glow {
  if held(Key.Right) and x < 72 { x += 1 }
  if held(Key.Left) and x > 16 { x -= 1 }
  if pressed(Key.Left) or pressed(Key.Right) { play step }
  glow = max(glow - 1, 0)
  if x >= 60 and not taken { taken = true  glow = 60  play pick }
}
system volume writes loud {
  if pressed(Key.Up) { loud = min(loud + 1, 5) }
  if pressed(Key.Down) { loud = max(loud - 1, 0) }
}
tick { walk volume }

draw {
  tiles(pond)
  image(torch, 20, 20)
  blend Additive 35 { circle(22, 22, 9, #orange) }     // 횃불의 빛
  if not taken { image(gem, 62, 34) }
  blend Alpha 40 { circle(x + 2, 40, 3, #black) }      // 그림자
  rect(x, 32, 4, 8, #red)
  blend Additive glow { circle(62, 34, 12, #yellow) }  // 사그라지는 빛
}
```

## 명세

```moru
intent LIFE "체력이 0이 되면 바로 끝난다"                  // 사용자의 말을 그대로
intent FUN "타격감이 좋다" manual                          // 기계가 판단할 수 없는 것만

rule dead_is_over for LIFE: always hp == 0 implies mode == Mode.Over
rule score_grows for LIFE: step score >= old(score) or old(mode) != Mode.Play
rule foes_on_screen for LIFE: each f in foes: f.y <= 240
rule none_landed for LIFE: always count(f in foes: f.y > 201) == 0
rule best_is_best for LIFE: always best >= score

goal can_lose for LIFE: reach mode == Mode.Over within 3600 toward 0 - hp

scenario start_game for LIFE {
  seed 7                       // 없으면 1
  press Key.Start              // 1틱 누르고 1틱 뗀다
  hold Key.Left, Key.A for 30
  mouse (100, 50)
  wait 10
  expect mode == Mode.Play and hp == 3 and playing(theme)
  restart                      // 껐다 켠다. save만 남는다
  expect mode == Mode.Title and best > 0
}
```

규칙 하나가 여러 의도를 맡아도 된다: `rule r for LIFE, FUN: ...`. `playing(음악)` 은 scenario에서만 쓴다. `within`, `for`, `wait` 의 수에는 상수식도 쓸 수 있다(`hold Key.A for 2 * RELOAD`).

| 종류 | 보증 | 방법 |
|---|---|---|
| 타입 범위, 첨자, 나눗셈, 이중 kill | 모든 입력에서 언제나 | 증명 |
| `rule always` | start 뒤와 **모든 system이 끝날 때마다** 참 | 증명 (귀납) |
| `rule step` | system 하나의 전후. `old(식)` 은 그 system 시작 때 값. `old(a[i])` 처럼 배열의 칸도 된다 | 증명 |
| `rule each` | 풀의 살아 있는 모든 원소에 대해 always | 증명 (array의 칸을 직접 읽지는 못함) |
| `goal reach` | 그런 상태에 닿는 입력이 실제로 있음 | 기록을 찾아 재생으로 확인 |
| `scenario` | 정해진 입력의 결과 | 실행 |

## 증명기가 아는 것과 모르는 것

- system은 하나씩 따로 증명된다. 시작 상태는 "타입 범위와 always/each 규칙을 만족하는 **임의의** 상태"다. 실제로는 불가능한 상태가 반례로 나오면 그것을 막는 always 규칙을 더한다.
- 앞 system이 이미 처리한 일도 모른다. `tick { move steer }` 에서 move가 언제나 `moving` 을 끈다 해도 steer의 시작 상태에는 `moving == true` 가 있다. `when ... and not moving` 으로 적거나 규칙으로 막는다.
- 함께 바뀌어야 하는 값(hp와 mode)은 같은 system에서 바꾼다.
- 반복은 불변식을 자동으로 찾는다: always/step/each 규칙, 값이 늘기만/줄기만 함, 반복 전에 읽은 배열 칸이 그대로임. 그보다 복잡하면 `keep` 을 적는다. "지금까지 본 칸은 모두 ~이다"는 적을 수 없다.
- array와 풀 전체에 대한 사실은 모아 세기로 적는다: `always gems == count(i in 0 to 299: taken[i])`, `always all(i in 0 to 9: a[i] <= limit)`, `always any(f in foes: f.boss) implies mode == Mode.Boss`. 칸 하나, 원소 하나가 바뀔 때마다 증명기가 그 값을 따라간다. 규칙으로 적지 않은 관계는 다음 system에서 잊는다.
- 규칙의 모아 세기는 본문이 **도는 자리 하나와 전역 값**만 읽어야 한다. `a[i]` 는 되고 `a[i + 1]`(이웃끼리의 비교, 정렬)은 E030이다. 그런 성질은 scenario로 확인한다.
- data와 map의 내용은 정확히 안다. 풀의 두 원소 사이의 관계("서로 겹치지 않는다")는 규칙으로 적을 수 없다.
- 변수끼리의 곱은 어림한다. 상수를 곱하거나 나누는 것은 정확하다.
