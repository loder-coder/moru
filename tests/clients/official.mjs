// 공식 TypeScript SDK 로 `moru mcp` 를 확인한다. SDK 가 답의 꼴을 스스로 검사한다.
//
//   npm install --ignore-scripts @modelcontextprotocol/sdk@1.32.3
//   node official.mjs <moru 실행 파일>          (SDK 를 설치한 폴더에 복사해 두고)

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { Client } from "@modelcontextprotocol/sdk/client/index.js";
import { StdioClientTransport } from "@modelcontextprotocol/sdk/client/stdio.js";

const exe = resolve(process.argv[2]);
const top = mkdtempSync(join(tmpdir(), "moru-node-"));
try {
  const dir = join(top, "game");
  execFileSync(exe, ["new", dir], { stdio: "ignore" });
  const wire = new StdioClientTransport({ command: exe, args: ["mcp", dir], stderr: "pipe" });
  let noise = "";
  wire.stderr.on("data", (d) => (noise += d));
  const c = new Client({ name: "official", version: "0" });
  await c.connect(wire);
  assert.equal(c.getServerVersion().name, "moru");
  const { tools } = await c.listTools();
  const call = async (name, args = {}) => {
    const r = await c.callTool({ name, arguments: args });
    assert.ok(!r.isError, `${name}: ${r.content[0].text}`);
    return r.content;
  };
  const said = (x) => JSON.parse(x[0].text);
  assert.equal(said(await call("game_start")).game, "g1");
  said(await call("game_state"));
  assert.equal(said(await call("game_step", { input: "Start*1, _*30, Right*20" })).tick, 51);
  const [shot] = await call("game_shot");
  assert.equal(shot.mimeType, "image/png");
  assert.equal(Buffer.from(shot.data, "base64").subarray(1, 4).toString(), "PNG");
  assert.equal(said(await call("game_goto", { tick: 10 })).tick, 10);
  assert.equal(said(await call("game_save_trace", { name: "node" })).ticks, 10);
  assert.ok((await c.callTool({ name: "game_step", arguments: {} })).isError);
  await assert.rejects(c.callTool({ name: "accept", arguments: {} }), /-32602/);
  await c.ping();
  await c.close();
  assert.equal(noise, "");
  console.log(`TypeScript SDK: 도구 ${tools.length}개, 시작부터 기록 저장까지 됨`);
} finally {
  rmSync(top, { recursive: true, force: true });
}
