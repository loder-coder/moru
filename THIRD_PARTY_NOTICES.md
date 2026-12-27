# 다른 사람의 저작물

moru 에 들어 있는 코드와 자료 가운데 다른 사람이 만든 것이다. `moru licenses` 로도 볼 수 있다.

## 소스에 옮겨 온 코드

### spritefusion-pixel-snapper, palette-pixel-snapper

- 원본: https://github.com/Hugo-Dz/spritefusion-pixel-snapper , https://github.com/bamboo-b/palette-pixel-snapper
- 옮긴 곳: `src/snap.rs` (격자 찾기, 칸마다 다수결, k-means, OKLab 색 맞추기를 발췌해 고침)

```
MIT License

Copyright (c) 2025 Hugo Duprez

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the “Software”), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED “AS IS”, WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.```

## 글꼴

- 갈무리11 (SIL OFL 1.1): `assets/font.bin`. 전문은 `assets/OFL.txt`

## Rust 크레이트

- 목록과 전문은 `assets/CRATES.txt` (`python tools/notices.py` 로 만든다)
