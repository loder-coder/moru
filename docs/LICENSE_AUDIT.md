# 라이선스 점검 (2026-12-27)

## 규칙

1. 소스를 옮겨 오는 것은 **MIT만** 한다. 저장소에 라이선스 전문이 있어야 하고, 문서끼리 어긋나면 옮기지 않는다.
2. 옮긴 파일의 머리에 원본 주소와 저작권자를 적고, 전문을 [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md)에 넣는다.
3. 크레이트로 쓰는 것은 MIT, Apache-2.0, Zlib, BSD, Unicode-3.0까지. GPL, AGPL은 쓰지 않는다.
4. 그림과 소리는 `assets.json`에 출처와 라이선스를 적는다. 모르면 비워 두고, 빌드 전에 사람이 정한다.

## 지금 들어 있는 것

| 무엇 | 라이선스 | 알림 |
|---|---|---|
| `src/snap.rs`의 일부 (spritefusion-pixel-snapper, palette-pixel-snapper) | MIT, (c) 2025 Hugo Duprez | 파일 머리, THIRD_PARTY_NOTICES.md |
| 갈무리11 글꼴 | SIL OFL 1.1 | assets/OFL.txt |
| Rust 크레이트 29개 | MIT 또는 MIT를 고를 수 있는 것 26, Zlib 2(foldhash, zlib-rs), MIT/Apache와 Unicode-3.0을 함께 지켜야 하는 것 1(unicode-ident) | assets/CRATES.txt |

`moru licenses`가 셋을 모두 보여 준다. `moru build`로 만든 게임에도 같은 코드가 들어가므로, **게임을 나눠 줄 때 이 알림을 함께 넣어야 한다.** 지금은 손으로 해야 하고(`moru licenses > LICENSES.txt`), 빌드가 저절로 만들게 하는 것은 할 일에 있다.

## 옮기지 않기로 한 것

| 저장소 | 까닭 |
|---|---|
| OREBRON/godot-mcp | 라이선스가 없다. 공개되어 있어도 쓸 권리는 없다 |
| PlayableIntelligence/game-creator | README는 MIT, package.json은 ISC, 라이선스 파일은 없음. 일부 게임은 AGPL이 필요하다고도 적혀 있다 |
| LibreSprite | GPL-2.0 |
| awesome-gamedev-agent-skills | Apache-2.0. 쓸 수는 있으나 MIT만 옮긴다는 지시에 따라 참고만 |
| rmcp (공식 Rust MCP) | Apache-2.0. 필요한 부분이 작아 직접 만든다 |

## 정해야 할 것

- **moru 자신의 라이선스가 없다.** 저장소는 공개지만 지금은 아무도 쓸 수 없다. MIT 코드가 들어 있어도 moru의 라이선스는 자유롭게 고를 수 있다. 사용자가 정한다.
- 팔레트, 폰트, 효과음 묶음을 더할 때마다 이 표에 더한다.
