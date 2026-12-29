// 진짜 창을 띄워 보는 시험. 사람 대신 DevTools 로 누르고 친다. Node 22 이상이면 되고 설치할 것은 없다.
//
//   cargo build --release
//   node tests/window.mjs                       (target/release/moru-studio.exe 를 띄운다)
//   node tests/window.mjs <실행 파일> <그림을 남길 폴더>
//
// 한글은 브라우저의 조합 이벤트까지만 본다(Input.imeSetComposition). 진짜 Windows 입력기는 사람이 쳐 봐야 한다.
// 폴더를 고르는 창은 Windows 의 것이라 여기서 누르지 않는다.
//
// 관리자로 돌리면 WebView2 가 아래의 환경 변수를 무시한다. 그때는 PORT 를 HKLM 의 정책으로 준다 (.github/workflows/ci.yml 의 studio)

import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { createServer } from 'node:http'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

const here = dirname(fileURLToPath(import.meta.url))
const exe = resolve(process.argv[2] ?? join(here, '../target/release/moru-studio.exe'))
const pictures = process.argv[3]
const top = mkdtempSync(join(tmpdir(), 'moru-window-'))
const nap = ms => new Promise(r => setTimeout(r, ms))
const PORT = 9351
const pages = () => fetch(`http://127.0.0.1:${PORT}/json`).then(r => r.json()).catch(() => null)

// A 를 누르고 있으면 화면 전체가 하얗다. 가운데 칸은 마우스를 누르고 있으면 빨갛다
const project = join(top, '한글 폴더')
const write = (path, text) => { mkdirSync(dirname(join(project, path)), { recursive: true }); writeFileSync(join(project, path), text) }
const GAME = `game "창 시험" { screen 160 90 }
state { t: int[0 to 100000] = 0  mx: int[0 to 159] = 0 }
save { best: int[0 to 1000] = 0 }
system go writes t, mx, best { t = min(t + 1, 100000)  mx = clamp(mouse_x, 0, 159)  if pressed(Key.A) { best = min(best + 1, 1000) } }
tick { go }
draw { background(if held(Key.A) then #white else #black) rect(60, 30, 40, 30, if held(Key.Click) then #red else #blue) rect(mx, 85, 1, 5, #green) }
`
write('src/game.moru', GAME)
write('spec/spec.moru', 'intent BEST "기록은 줄지 않는다"\nrule grows for BEST: step best >= old(best)\n')

/** 띄운 Studio 하나와 이야기하는 길 */
async function studio(...args) {
  // 앞에 띄운 Studio 의 브라우저가 다 꺼진 뒤에 띄운다
  for (let i = 0; i < 40 && await pages(); i++) await nap(250)
  assert.equal(await pages(), null, `${PORT} 을 다른 것이 쓰고 있음`)
  const app = spawn(exe, args, {
    env: { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}`, WEBVIEW2_USER_DATA_FOLDER: join(top, 'web') },
    stdio: ['ignore', 'inherit', 'inherit'],
  })
  const gone = new Promise(r => app.once('exit', r))
  let page
  for (let i = 0; i < 120 && !page && app.exitCode === null; i++) {
    await nap(250)
    page = (await pages())?.find(p => p.type === 'page' && p.url.includes('tauri'))
  }
  if (!page) {
    const why = app.exitCode !== null ? `Studio 가 ${app.exitCode} 로 끝남` : await pages() ? 'Studio 의 화면이 없음' : `${PORT} 이 열리지 않음`
    app.kill()
    assert.fail(`Studio 의 화면에 닿지 못함: ${why}`)
  }
  const ws = new WebSocket(page.webSocketDebuggerUrl)
  await new Promise(r => (ws.onopen = r))
  const waits = new Map(), wrong = []
  let id = 0
  ws.onmessage = m => {
    const v = JSON.parse(m.data)
    if (v.id) waits.get(v.id)(v)
    else if (v.method === 'Runtime.exceptionThrown' || v.method === 'Log.entryAdded' && v.params.entry.level === 'error') wrong.push(JSON.stringify(v.params).slice(0, 500))
  }
  const call = (method, params = {}) => new Promise((ok, no) => {
    waits.set(++id, v => v.error ? no(new Error(`${method}: ${v.error.message}`)) : ok(v.result))
    ws.send(JSON.stringify({ id, method, params }))
  })
  const js = async text => {
    const r = await call('Runtime.evaluate', { expression: text, awaitPromise: true, returnByValue: true })
    assert.ok(!r.exceptionDetails, `${text}: ${r.exceptionDetails?.exception?.description}`)
    return r.result.value
  }
  const until = async (what, text) => {
    for (let i = 0; i < 100; i++) {
      if (await js(text)) return
      await nap(50)
    }
    assert.fail(`${what}: 기다려도 되지 않음. ${await js('document.body.innerText')}`)
  }
  const said = i => js(`document.getElementById('${i}').textContent`)
  const press = i => js(`document.getElementById('${i}').click()`)
  const key = (type, code, more = {}) => call('Input.dispatchKeyEvent', { type, code, key: code, ...more })
  // 게임의 점 하나의 색
  const dot = (x, y) => js(`[...document.getElementById('screen').getContext('2d').getImageData(${x}, ${y}, 1, 1).data.slice(0, 3)].join()`)
  // A 를 누른 것이 게임에 닿았는가
  const lit = async () => +(await dot(5, 5)).split(',')[0] > 127
  const shot = async name => {
    if (pictures) writeFileSync(join(pictures, `${name}.png`), Buffer.from((await call('Page.captureScreenshot')).data, 'base64'))
  }
  await call('Runtime.enable')
  await call('Log.enable')
  await call('Emulation.setFocusEmulationEnabled', { enabled: true })
  await until('화면이 그려지기', `document.getElementById('run')?.textContent`)
  return { app, gone, call, js, until, said, press, key, dot, lit, shot, wrong }
}

const ran = []
const step = async (name, f) => {
  await f()
  ran.push(name)
  console.log(`ok  ${name}`)
}

let s
try {
  s = await studio()

  await step('아무것도 열지 않으면 돌릴 수 없다', async () => {
    assert.equal(await s.js(`['play', 'stop', 'again'].every(i => document.getElementById(i).disabled)`), true)
    assert.equal(await s.js(`document.getElementById('empty').hidden`), false)
    await s.shot('1-빈-화면')
  })

  await step('화면은 허락한 것만 할 수 있다', async () => {
    const ask = (name, args = {}) => s.js(`window.__TAURI__.core.invoke(${JSON.stringify(name)}, ${JSON.stringify(args)}).then(() => '됨', e => '막힘: ' + e)`)
    for (const name of ['accept', 'open', 'plugin:fs|read_text_file', 'plugin:shell|open', 'plugin:window|close', 'plugin:webview|create_webview_window', 'plugin:event|emit']) {
      assert.match(await ask(name), /^막힘/, name)
    }
    assert.match(await ask('text', { file: '../../secret.txt' }), /^막힘/)
    // 바깥으로 나가거나, 바깥의 것을 부르거나, 글을 코드로 돌릴 수 없다. 바깥은 이 시험이 띄운 서버이고, 닿은 것을 거기서 센다
    const hits = []
    const outside = createServer((q, a) => { hits.push(q.url); a.end('window.hacked = 1') })
    await new Promise(r => outside.listen(0, '127.0.0.1', r))
    const to = path => JSON.stringify(`http://127.0.0.1:${outside.address().port}/${path}`)
    const before = await s.js('location.href')
    await s.js(`fetch(${to('fetch')}, { mode: 'no-cors' }).catch(() => 0)`)
    await s.js(`navigator.sendBeacon(${to('beacon')}, 'x'), 0`)
    await s.js(`{ const i = new Image; i.src = ${to('image')}; const e = document.createElement('script'); e.src = ${to('script')}; document.body.append(e) }`)
    await s.js(`{ const e = document.createElement('iframe'); e.src = ${to('frame')}; document.body.append(e) }`)
    await s.js(`{ const e = document.createElement('script'); e.textContent = 'window.hacked = 1'; document.body.append(e) }`)
    await s.js(`{ const e = document.createElement('div'); e.innerHTML = '<img src=x onerror="window.hacked = 1">'; document.body.append(e) }`)
    await s.js(`window.open(${to('open')}), 0`)
    await s.js(`{ const e = document.createElement('form'); e.action = ${to('form')}; document.body.append(e); e.submit() }`)
    await s.js(`location.href = ${to('away')}`)
    await nap(700)
    outside.close()
    assert.deepEqual(hits, [], '바깥에 닿음')
    assert.equal(await s.js('window.hacked ?? null'), null, '글이 코드로 돌았음')
    assert.equal(await s.js('location.href'), before)
    s.wrong.length = 0 // 막힌 것들이 남긴 기록
  })

  await step('한글을 조합하는 중의 Enter 와 지우기', async () => {
    const box = () => s.js(`document.getElementById('say').value`)
    const lines = () => s.js(`[...document.querySelectorAll('#said li')].map(l => l.textContent)`)
    const compose = text => s.call('Input.imeSetComposition', { text, selectionStart: text.length, selectionEnd: text.length })
    const ime = { windowsVirtualKeyCode: 229, key: 'Process' }
    const enter = async (vk = 13) => {
      const how = vk === 13 ? { windowsVirtualKeyCode: 13, key: 'Enter', text: '\r' } : { ...ime }
      await s.key('keyDown', 'Enter', how)
      await s.key('keyUp', 'Enter', { windowsVirtualKeyCode: 13, key: 'Enter' })
    }
    await s.js(`document.getElementById('say').focus()`)
    // 조합 중인 글자가 바로 보인다
    for (const [part, sees] of [['ㅎ', 'ㅎ'], ['하', '하'], ['한', '한']]) {
      await compose(part)
      assert.equal(await box(), sees)
    }
    await s.call('Input.insertText', { text: '한' })
    await compose('그')
    await compose('글')
    assert.equal(await box(), '한글')
    // 조합 중의 Enter 는 글자를 끝맺는 것이므로 문장이 잘려 나가지 않는다.
    // Windows 는 키의 이름을 Process(229)로 주고, 그대로 Enter 라고 주는 입력기도 있다
    await enter(229)
    assert.deepEqual([await box(), await lines()], ['한글', []])
    await s.key('rawKeyDown', 'Enter', { windowsVirtualKeyCode: 13, key: 'Enter' })
    assert.deepEqual([await box(), await lines()], ['한글', []], '조합하던 문장이 잘려 나감')
    // 입력기가 글자를 끝맺고 나서 오는 진짜 Enter 에 한 번만 나간다
    await s.call('Input.insertText', { text: '글' })
    await enter()
    assert.deepEqual([await box(), await lines()], ['', ['한글']])
    await enter()
    assert.deepEqual(await lines(), ['한글'], '빈 줄이 나감')

    // 조합 중 지우기: 낱자만 지워지고 앞의 글자는 그대로다
    await s.call('Input.insertText', { text: '게임' })
    for (const part of ['만', '마', 'ㅁ', '']) await compose(part)
    assert.equal(await box(), '게임')

    // 조합하다가 다른 곳을 누르면 그때까지의 글자가 남는다
    await compose('을')
    await s.js(`document.getElementById('choose').focus()`)
    assert.equal(await box(), '게임을')
    await s.js(`{ const b = document.getElementById('say'); b.focus(); b.setSelectionRange(3, 3) }`)

    // 한영 섞기, 줄바꿈, 붙여넣기, 긴 글
    await s.call('Input.insertText', { text: ' 2D RPG 로' })
    await s.key('keyDown', 'Enter', { windowsVirtualKeyCode: 13, key: 'Enter', text: '\r', modifiers: 8 })
    const long = '아주 긴 문장입니다. '.repeat(200)
    await s.js(`document.execCommand('insertText', false, ${JSON.stringify(long)})`)
    assert.equal(await box(), `게임을 2D RPG 로\n${long}`)
    await enter()
    assert.deepEqual(await lines(), ['한글', `게임을 2D RPG 로\n${long.trim()}`])
    assert.equal(await s.js(`document.documentElement.scrollHeight <= innerHeight`), true, '긴 글이 화면을 밀어냄')
    await s.shot('2-대화')
  })
  s.app.kill()
  await s.gone

  s = await studio(project)
  await step('프로젝트를 열면 파일, 검수, 첫 화면이 나온다', async () => {
    await s.until('검수', `document.getElementById('check').textContent.startsWith('증명')`)
    assert.equal(await s.said('name'), '한글 폴더')
    assert.equal(await s.js(`[...document.querySelectorAll('#files button')].map(b => b.textContent).join()`), 'src/game.moru,spec/spec.moru')
    assert.equal(await s.said('run'), '꺼져 있음')
    assert.equal(await s.said('approval'), '명세를 아직 승인하지 않음')
    await s.until('첫 화면', `document.getElementById('screen').width === 160`)
    await s.js(`document.querySelector('#files button').click()`)
    await s.until('소스 보기', `!document.getElementById('paper').hidden`)
    assert.equal(await s.said('text'), GAME)
    await s.shot('3-소스')
  })

  await step('돌리고, 키보드와 마우스로 조종한다', async () => {
    await s.press('play')
    await s.until('실행', `document.getElementById('run').textContent === '실행 중 · 0:01'`)
    assert.equal(await s.js(`document.getElementById('paper').hidden && document.activeElement.id === 'screen'`), true)
    assert.equal(await s.lit(), false)
    await s.key('rawKeyDown', 'KeyZ', { windowsVirtualKeyCode: 90 })
    await nap(150)
    assert.equal(await s.lit(), true)
    // 떼는 것을 못 보고 초점을 잃어도 눌린 채로 남지 않는다
    await s.js(`document.getElementById('say').focus()`)
    await nap(150)
    assert.equal(await s.lit(), false)
    // 글을 쓰는 동안의 키는 게임에 가지 않는다
    await s.key('rawKeyDown', 'KeyZ', { windowsVirtualKeyCode: 90 })
    await nap(150)
    assert.equal(await s.lit(), false)
    await s.key('keyUp', 'KeyZ', { windowsVirtualKeyCode: 90 })

    const at = await s.js(`(b => ({ x: b.left + b.width / 2, y: b.top + b.height / 2 }))(document.getElementById('screen').getBoundingClientRect())`)
    const blue = await s.dot(80, 45)
    await s.call('Input.dispatchMouseEvent', { type: 'mouseMoved', ...at })
    await s.call('Input.dispatchMouseEvent', { type: 'mousePressed', button: 'left', clickCount: 1, ...at })
    await nap(150)
    assert.notEqual(await s.dot(80, 45), blue)
    assert.notEqual(await s.dot(80, 87), await s.dot(20, 87), '마우스의 자리가 게임에 닿지 않음')
    await s.shot('4-실행')
    await s.call('Input.dispatchMouseEvent', { type: 'mouseReleased', button: 'left', clickCount: 1, ...at })
    await nap(150)
    assert.equal(await s.dot(80, 45), blue)
  })

  await step('화면을 다시 불러도 게임은 이어진다', async () => {
    await s.js('location.reload()')
    await nap(500)
    await s.until('다시 그려지기', `document.getElementById('run')?.textContent.startsWith('실행 중')`)
    const clock = await s.said('run')
    await s.until('게임이 이어지기', `document.getElementById('run').textContent > ${JSON.stringify(clock)}`)
    await s.js(`document.getElementById('screen').focus()`)
    await s.key('rawKeyDown', 'KeyZ', { windowsVirtualKeyCode: 90 })
    await nap(150)
    assert.equal(await s.lit(), true)
    await s.key('keyUp', 'KeyZ', { windowsVirtualKeyCode: 90 })
  })

  await step('소스의 오류와 고친 것이 저절로 보인다', async () => {
    write('src/game.moru', GAME.replace('t + 1', 'tt + 1'))
    await s.until('오류', `document.getElementById('check').textContent.startsWith('소스를 읽을 수 없음')`)
    assert.match(await s.said('run'), /^실행 중.*파일이 바뀌었습니다/)
    assert.match(await s.said('problems'), /src\/game\.moru:4:/)
    await s.press('again')
    await s.until('돌리지 못함', `document.getElementById('run').textContent.startsWith('돌리지 못함')`)
    await s.shot('5-오류')
    write('src/game.moru', GAME)
    await s.until('고친 것', `document.getElementById('check').textContent.startsWith('증명') && document.getElementById('notes').hidden`)
    await s.press('play')
    await s.until('실행', `document.getElementById('run').textContent.startsWith('실행 중')`)
    await s.press('stop')
    await s.until('중지', `document.getElementById('run').textContent === '꺼져 있음'`)
  })

  await step('갑자기 꺼져도 다시 켜서 이어 한다', async () => {
    await s.press('play')
    await s.until('실행', `document.getElementById('run').textContent.startsWith('실행 중')`)
    for (let i = 0; i < 3; i++) {
      await s.key('rawKeyDown', 'KeyZ', { windowsVirtualKeyCode: 90 })
      await nap(60)
      await s.key('keyUp', 'KeyZ', { windowsVirtualKeyCode: 90 })
      await nap(60)
    }
    await nap(1300)
    assert.deepEqual(s.wrong, [])
    s.app.kill('SIGKILL')
    await s.gone
    assert.ok(JSON.parse(readFileSync(join(project, 'proof/play.save.json'), 'utf8')).best >= 3)
    s = await studio(project)
    await s.press('play')
    await s.until('실행', `document.getElementById('run').textContent.startsWith('실행 중')`)
  })

  await step('창을 닫으면 저장을 마치고 끝난다', async () => {
    const best = () => JSON.parse(readFileSync(join(project, 'proof/play.save.json'), 'utf8')).best
    const before = best()
    await s.press('again')
    await nap(200)
    await s.key('rawKeyDown', 'KeyZ', { windowsVirtualKeyCode: 90 })
    await nap(100)
    // 저장은 1초에 한 번이므로 아직 적히지 않았다. 닫으라는 말을 창에 보낸다 (강제로 끄는 것이 아니다)
    assert.equal(best(), before)
    assert.deepEqual(s.wrong, [])
    spawn('taskkill', ['/PID', String(s.app.pid)], { stdio: 'ignore' })
    assert.equal(await Promise.race([s.gone, nap(5000).then(() => '닫히지 않음')]), 0)
    assert.equal(best(), before + 1)
  })

  await step('없는 폴더는 까닭을 말한다', async () => {
    s = await studio(join(top, '없는 폴더'))
    await s.until('까닭', `document.getElementById('trouble').textContent.includes('없는 폴더')`)
    await s.shot('6-없는-폴더')
    assert.deepEqual(s.wrong, [])
  })
  console.log(`${ran.length}가지 통과`)
} finally {
  s?.app.kill()
  await s?.gone
  // 딸린 브라우저 프로세스가 파일을 놓을 때까지
  for (let i = 0; i < 20 && existsSync(top); i++) {
    await nap(250)
    try { rmSync(top, { recursive: true, force: true }) } catch {}
  }
}
process.exit(0)
