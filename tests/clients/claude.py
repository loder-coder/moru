"""진짜 Claude Code 로 `moru mcp` 를 확인한다. 이 컴퓨터에서만 (CI 에서는 돌지 않는다. 로그인과 사용량이 필요하다).

    python tests/clients/claude.py <moru 실행 파일> [모델]

1. 그림: 화면에만 그려지고 상태에는 없는 숫자를 읽어야 한다. 그림이 그림으로 전해지지 않으면 맞힐 수 없다.
2. 놀이: 목표에 닿아 기록을 남겨야 한다. AI의 말이 아니라 기록을 다시 돌려 확인한다.

AI에게는 game_* 도구만 준다. 소스와 파일은 볼 수 없다.
"""

import json, pathlib, random, subprocess, sys, tempfile

sys.stdout.reconfigure(encoding="utf-8")
exe = str(pathlib.Path(sys.argv[1]).resolve())
model = sys.argv[2] if len(sys.argv) > 2 else "sonnet"
secret = random.randint(1000, 9999)
GAME = f"""game "확인" {{ screen 96 64 }}
enum Mode {{ Title, Play, Win }}
state {{ mode: Mode = Mode.Title  x: int[0 to 88] = 4 }}
system begin when mode == Mode.Title writes mode {{ if pressed(Key.Start) {{ mode = Mode.Play }} }}
system walk when mode == Mode.Play writes x, mode {{
  if held(Key.Right) {{ x = min(x + 1, 88) }}
  if held(Key.Left) {{ x = max(x - 1, 0) }}
  if x >= 60 and x < 68 and pressed(Key.A) {{ mode = Mode.Win }}
}}
tick {{ begin walk }}
draw {{ background(#1a1c2c)  text(6, 6, #f4f4f4, "{secret}")  rect(60, 40, 16, 12, #38b764)  rect(x, 42, 8, 8, #ef7d57) }}"""
SPEC = 'intent WIN "초록 칸에서 A를 누르면 이긴다"\ngoal can_win for WIN: reach mode == Mode.Win within 600'

with tempfile.TemporaryDirectory() as top:
    d = pathlib.Path(top) / "game"
    for f, t in [("src/game.moru", GAME), ("spec/spec.moru", SPEC)]:
        (d / f).parent.mkdir(parents=True, exist_ok=True)
        (d / f).write_text(t, encoding="utf-8")
    config = pathlib.Path(top) / "mcp.json"
    config.write_text(json.dumps({"mcpServers": {"moru": {"command": exe, "args": ["mcp", str(d)]}}}))
    empty = pathlib.Path(top) / "empty"
    empty.mkdir()
    tools = [f"mcp__moru__game_{t}" for t in ["start", "step", "state", "shot", "goto", "save_trace"]] + ["mcp__moru__guide"]
    ask = "켜 둔 게임을 moru 도구로 해 봐. 1) 화면 왼쪽 위에 적힌 네 자리 수를 읽어. 2) 목표에 닿을 때까지 해. 3) 그 플레이를 claude 라는 이름으로 남겨. 마지막에 `수: ####` 한 줄로만 답해."
    r = subprocess.run(["claude", "-p", "--model", model, "--tools", "", "--strict-mcp-config", "--mcp-config", str(config), "--allowedTools", *tools,
                        "--no-session-persistence", "--max-budget-usd", "1", "--output-format", "stream-json", "--verbose", "--", ask],
                       cwd=empty, capture_output=True, stdin=subprocess.DEVNULL, timeout=300)
    out = [json.loads(l) for l in r.stdout.decode("utf-8").splitlines() if l.startswith("{")]
    first = next(m for m in out if m.get("subtype") == "init")
    last = next(m for m in out if m["type"] == "result")
    results = [c for m in out if m["type"] == "user" for c in m["message"]["content"] if isinstance(c, dict) and c.get("type") == "tool_result"]
    steps = [(c["name"][11:], json.dumps(c["input"], ensure_ascii=False)[:160]) for m in out if m["type"] == "assistant" for c in m["message"]["content"] if c["type"] == "tool_use"]
    steps = list(zip(steps, [str(c["content"])[:200] for c in results]))
    pictures = [x for c in results if isinstance(c["content"], list) for x in c["content"] if x["type"] == "image"]
    print("Claude Code", first.get("claude_code_version", ""), first["model"], "연결", first["mcp_servers"][0]["status"], "·", last["num_turns"], "턴", round(last["duration_ms"] / 1000), "초 $", round(last["total_cost_usd"], 3))
    print("도구 호출", len(results), "오류", sum(bool(c.get("is_error")) for c in results), "그림", len(pictures), {x["source"]["media_type"] for x in pictures})
    assert first["mcp_servers"][0]["status"] == "connected" and not last["permission_denials"], (steps, last["result"][:300])
    assert str(secret) in last["result"], f"화면의 수 {secret} 을(를) 읽지 못함: {last['result'][:200]}"
    assert (d / "proof/play/claude.trace").exists(), ("기록을 남기지 않음", steps, last["result"][:300])
    v = json.loads(subprocess.run([exe, "sim", str(d), "--replay", "play/claude"], capture_output=True).stdout)
    assert v["state"]["mode"] == "Win", v
    print(f"화면에만 있는 수 {secret} 을(를) 읽음. 기록을 다시 돌려 {v['tick']}틱에 목표에 닿음")
