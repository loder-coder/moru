// 진짜 Studio 로 재는 게임(benches/stage)을 오래 돌리며 느려지거나 메모리가 새지 않는지 본다. Node 22 이상, Windows.
//
//   cargo build --release
//   node benches/long.mjs 35            (분)
//
// 창은 다른 창들의 뒤에 두고, 가려져도 계속 그리게 한다. 1분마다 한 줄: 그린 장, 장 사이의 틈, CPU, 메모리.
// 결과는 docs/STUDIO_ARCHITECTURE.md 에 옮긴다. CI 에서는 돌지 않는다.

import { spawn } from 'node:child_process'
import { cpSync, mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { createInterface } from 'node:readline'
import { fileURLToPath } from 'node:url'

const minutes = +(process.argv[2] ?? 35)
const here = fileURLToPath(new URL('..', import.meta.url))
const nap = ms => new Promise(r => setTimeout(r, ms))
const top = mkdtempSync(join(tmpdir(), 'moru-long-'))
cpSync(join(here, 'benches/stage'), join(top, 'stage'), { recursive: true })
const app = spawn(join(here, 'target/release/moru-studio.exe'), [join(top, 'stage')], {
  env: { ...process.env, WEBVIEW2_USER_DATA_FOLDER: join(top, 'web'), WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: '--remote-debugging-port=9371 --disable-backgrounding-occluded-windows --disable-features=CalculateNativeWinOcclusion' },
})
// 창을 뒤로 보내고, 물을 때마다 이 Studio 와 딸린 프로세스들의 CPU(초)와 메모리(MB)를 답한다
const watcher = spawn('powershell', ['-NoProfile', '-Command', `
Add-Type -Name W -Namespace U -MemberDefinition '[DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int w, int hh, uint f);'
while ($null -ne ($l = [Console]::In.ReadLine())) {
  if ($l -eq 'back') { [void][U.W]::SetWindowPos((Get-Process -Id ${app.pid}).MainWindowHandle, [IntPtr]1, 0, 0, 0, 0, 0x13); 'ok'; continue }
  $all = Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId; $ids = @(${app.pid}); $n = 0
  while ($n -lt $ids.Count) { $p = $ids[$n++]; $ids += @($all | Where-Object { $_.ParentProcessId -eq $p } | ForEach-Object { [int]$_.ProcessId }) }
  $ps = Get-Process -Id $ids -ErrorAction SilentlyContinue; $me = $ps | Where-Object { $_.Id -eq ${app.pid} }; $rest = $ps | Where-Object { $_.Id -ne ${app.pid} }
  '{0:f2} {1:f2} {2:f1} {3:f1}' -f $me.CPU, ($rest | Measure-Object CPU -Sum).Sum, ($me.PrivateMemorySize64 / 1MB), (($rest | Measure-Object PrivateMemorySize64 -Sum).Sum / 1MB)
}`], { stdio: ['pipe', 'pipe', 'inherit'] })
const answers = createInterface({ input: watcher.stdout })[Symbol.asyncIterator]()
const usage = async () => { watcher.stdin.write('see\n'); return (await answers.next()).value.split(' ').map(Number) }

try {
  let page
  for (let i = 0; i < 80 && !page; i++) {
    await nap(250)
    page = await fetch('http://127.0.0.1:9371/json').then(r => r.json()).then(l => l.find(p => p.url.includes('tauri'))).catch(() => null)
  }
  const ws = new WebSocket(page.webSocketDebuggerUrl)
  await new Promise(r => (ws.onopen = r))
  let id = 0
  const waits = new Map()
  ws.onmessage = m => { const v = JSON.parse(m.data); waits.get(v.id)?.(v.result) }
  const call = (method, params = {}) => new Promise(r => { waits.set(++id, r); ws.send(JSON.stringify({ id, method, params })) })
  const js = async e => { const r = await call('Runtime.evaluate', { expression: e, returnByValue: true, awaitPromise: true }); if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception.description); return r.result.value }
  await nap(2000)
  // 그릴 때마다 시각을 적는다
  await js(`{ const p = CanvasRenderingContext2D.prototype, draw = p.putImageData; window.times = []; p.putImageData = function (...a) { times.push(performance.now()); return draw.apply(this, a) } }`)
  await js(`document.getElementById('play').click()`)
  watcher.stdin.write('back\n')
  await answers.next()
  await nap(4000)
  console.log('| 분 | 그린 장/초 | 장 사이의 틈 ms (p99 / 가장 긴 것) | 33ms 넘는 틈 | CPU % (Studio + WebView2) | 메모리 MB (Studio + WebView2) | JS 힙 MB | 실행 상태 |')
  console.log('|--:|--:|--:|--:|--:|--:|--:|---|')
  let [before, t0] = [await usage(), Date.now()]
  await js('times.length = 0')
  for (let m = 1; m <= minutes; m++) {
    await nap(t0 + 60_000 - Date.now())
    const [times, said, heap] = await js(`[times.splice(0), document.getElementById('run').textContent, performance.memory.usedJSHeapSize / 1048576]`)
    const now = await usage(), secs = (Date.now() - t0) / 1000
    t0 = Date.now()
    const gaps = times.slice(1).map((t, i) => t - times[i]).sort((a, b) => a - b)
    const cpu = i => ((now[i] - before[i]) / secs * 100).toFixed(0)
    console.log(`| ${m} | ${(gaps.length / ((times.at(-1) - times[0]) / 1000)).toFixed(1)} | ${gaps[Math.floor(gaps.length * .99)].toFixed(1)} / ${gaps.at(-1).toFixed(1)} | ${gaps.filter(g => g > 33).length} | ${cpu(0)} + ${cpu(1)} | ${now[2]} + ${now[3]} | ${heap.toFixed(1)} | ${said} |`)
    before = now
  }
} finally {
  app.kill()
  watcher.kill()
  await nap(1500)
  try { rmSync(top, { recursive: true, force: true }) } catch {}
}
process.exit(0)
