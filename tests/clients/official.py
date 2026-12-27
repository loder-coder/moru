"""공식 Python SDK 와 공식 JSON 스키마로 `moru mcp` 를 확인한다.

    pip install mcp==2.4.1 jsonschema==4.26.0
    python tests/clients/official.py <moru 실행 파일> [스키마 폴더]

스키마 폴더에는 modelcontextprotocol 저장소의 schema/<판>/schema.json 을 <판>.json 으로 둔다. 없으면 내려받는다.
임시 폴더에 새 프로젝트를 만들어 쓰고, 끝나면 지운다.
"""

import asyncio, base64, json, pathlib, subprocess, sys, tempfile, urllib.request

from jsonschema import Draft202012Validator, Draft7Validator
from mcp import Client, StdioServerParameters
from mcp.client.stdio import stdio_client

sys.stdout.reconfigure(encoding="utf-8")
MODERN, LEGACY = "2026-07-28", ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"]
exe = str(pathlib.Path(sys.argv[1]).resolve())


async def play(where, mode):
    """시작부터 기록 저장까지 SDK 의 함수로만. SDK 가 답의 꼴을 스스로 검사한다"""
    server = StdioServerParameters(command=exe, args=["mcp", where])
    async with Client(stdio_client(server), mode=mode, read_timeout_seconds=60) as c:
        version = c.protocol_version
        tools = (await c.list_tools()).tools

        async def call(tool, /, **args):
            r = await c.call_tool(tool, args)
            assert not r.is_error, (tool, r.content[0].text)
            return r.content

        said = lambda content: json.loads(content[0].text)
        start = said(await call("game_start"))
        assert start["game"] == "g1" and start["keys"]
        said(await call("game_state"))
        step = said(await call("game_step", input="Start*1, _*30, Right*20"))
        assert step["tick"] == 51, step
        shot = await call("game_shot", last=3)
        assert shot[0].type == "image" and shot[0].mime_type == "image/png"
        assert base64.b64decode(shot[0].data, validate=True)[:8] == b"\x89PNG\r\n\x1a\n"
        assert said(await call("game_goto", tick=10))["tick"] == 10
        assert said(await call("game_save_trace", name=f"sdk-{mode}"))["ticks"] == 10
        wrong = await c.call_tool("game_step", {"input": "Jump*3"})
        assert wrong.is_error and "모르는 키" in wrong.content[0].text
    print(f"SDK {mode}: 판 {version}, 도구 {len(tools)}개, 시작부터 기록 저장까지 됨")
    return version


def check_schema(where, folder):
    """오간 말을 공식 스키마로 하나하나 검사한다"""
    n = 0
    for v in [MODERN, *LEGACY]:
        f = folder and pathlib.Path(folder) / f"{v}.json"
        url = f"https://raw.githubusercontent.com/modelcontextprotocol/modelcontextprotocol/main/schema/{v}/schema.json"
        d = json.loads(f.read_text(encoding="utf-8") if f and f.exists() else urllib.request.urlopen(url).read())
        key = "$defs" if "$defs" in d else "definitions"
        of = Draft202012Validator if key == "$defs" else Draft7Validator

        def fits(value, name):
            nonlocal n
            errors = [e.message[:200] for e in of({"$ref": f"#/{key}/{name}", key: d[key]}).iter_errors(value)]
            assert not errors, (v, name, errors, str(value)[:300])
            n += 1

        client = {"name": "t", "version": "0"}
        meta = {f"io.modelcontextprotocol/{k}": x for k, x in [("protocolVersion", v), ("clientInfo", client), ("clientCapabilities", {})]}
        calls = [("tools/list", {}, "ListToolsResult")]
        calls += [("tools/call", {"name": t, "arguments": a}, "CallToolResult") for t, a in [
            ("game_start", {}), ("game_step", {"input": "Start*1, _*9"}), ("game_state", {}), ("game_shot", {"last": 2}),
            ("game_goto", {"tick": 3}), ("game_step", {}), ("explain", {"code": "V01"}), ("guide", {"topic": "work"}), ("art_check", {})]]
        if v == MODERN:
            calls = [("server/discover", {}, "DiscoverResult")] + calls
        else:
            calls = [("initialize", {"protocolVersion": v, "capabilities": {}, "clientInfo": client}, "InitializeResult")] + calls
        calls += [("nope", {}, None), ("tools/call", {"name": "nope"}, None)]
        lines = []
        for i, (method, params, _) in enumerate(calls):
            lines.append(json.dumps({"jsonrpc": "2.0", "id": i, "method": method, "params": {**params, **({"_meta": meta} if v == MODERN else {})}}))
        r = subprocess.run([exe, "mcp", where], input=("\n".join(lines) + "\n").encode(), capture_output=True, timeout=60)
        answers = [json.loads(l) for l in r.stdout.decode("utf-8").splitlines()]
        assert r.returncode == 0 and not r.stderr and len(answers) == len(calls), (r.returncode, r.stderr[:300], len(answers))
        error = "JSONRPCErrorResponse" if "JSONRPCErrorResponse" in d[key] else "JSONRPCError"
        for (_, _, name), a in zip(calls, answers):
            fits(a, "JSONRPCMessage")
            fits(a["result"], name) if name else fits(a, error)
        for t in answers[1]["result"]["tools"]:
            fits(t, "Tool")
            Draft202012Validator.check_schema(t["inputSchema"])
    print(f"공식 스키마 {1 + len(LEGACY)}개 판: 말 {n}개가 모두 맞음")


with tempfile.TemporaryDirectory() as top:
    where = str(pathlib.Path(top) / "game")
    subprocess.run([exe, "new", where], check=True, capture_output=True)
    assert asyncio.run(play(where, "auto")) == MODERN
    assert asyncio.run(play(where, "legacy")) == LEGACY[0]
    check_schema(where, sys.argv[2] if len(sys.argv) > 2 else None)
