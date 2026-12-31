// 진짜 창을 띄워 보는 시험. 사람 대신 DevTools 로 누르고 친다. Node 22 이상이면 되고 설치할 것은 없다.
//
//   cargo build --release && cargo build --release --example claude
//   node tests/window.mjs                       (target/release/moru-studio.exe 를 띄운다)
//   node tests/window.mjs <실행 파일> <그림을 남길 폴더>
//
// 한글은 브라우저의 조합 이벤트까지만 본다(Input.imeSetComposition). 진짜 Windows 입력기는 사람이 쳐 봐야 한다.
// 폴더를 고르는 창은 Windows 의 것이라 여기서 누르지 않는다. 승인을 묻는 창은 dialog.ps1 이 사람 대신 누른다.
//
// 관리자로 돌리면 WebView2 가 아래의 환경 변수를 무시한다. 그때는 PORT 를 HKLM 의 정책으로 준다 (.github/workflows/ci.yml 의 studio)

import assert from 'node:assert/strict'
import { spawn, spawnSync } from 'node:child_process'
import { createServer } from 'node:http'
import { deflateSync, crc32 } from 'node:zlib'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { delimiter, dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

const here = dirname(fileURLToPath(import.meta.url))
const exe = resolve(process.argv[2] ?? join(here, '../target/release/moru-studio.exe'))
const pictures = process.argv[3]
// AI 작업의 시험은 가짜 claude(examples/claude.rs)로 한다. 진짜를 켜는 일은 없다
const stub = join(here, '../target/release/examples')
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

/** 한 가지 색의 8x8 PNG */
function png([r, g, b]) {
  const part = (kind, body) => {
    const data = Buffer.concat([Buffer.from(kind, 'latin1'), body]), out = Buffer.alloc(body.length + 12)
    out.writeUInt32BE(body.length)
    data.copy(out, 4)
    out.writeUInt32BE(crc32(data), body.length + 8)
    return out
  }
  const row = Buffer.from([0, ...Array(8).fill([r, g, b, 255]).flat()])
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), part('IHDR', Buffer.from([0, 0, 0, 8, 0, 0, 0, 8, 8, 6, 0, 0, 0])), part('IDAT', deflateSync(Buffer.concat(Array(8).fill(row)))), part('IEND', Buffer.alloc(0))])
}

/** 가짜 claude 가 있는 폴더. 비었으면 설치하지 않은 컴퓨터와 같다 */
let helper = []

/** 띄운 Studio 하나와 이야기하는 길 */
async function studio(...args) {
  // 앞에 띄운 Studio 의 브라우저가 다 꺼진 뒤에 띄운다
  for (let i = 0; i < 40 && await pages(); i++) await nap(250)
  assert.equal(await pages(), null, `${PORT} 을 다른 것이 쓰고 있음`)
  const app = spawn(exe, args, {
    env: { ...process.env, PATH: process.env.PATH.split(delimiter).filter(d => !existsSync(join(d, 'claude.exe'))).concat(helper).join(delimiter), WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}`, WEBVIEW2_USER_DATA_FOLDER: join(top, 'web') },
    stdio: ['ignore', 'inherit', 'inherit'],
  })
  const gone = new Promise(r => app.once('exit', r))
  // GitHub 의 기계에서는 처음 뜨는 데 보통 8초, 길게는 35초 넘게 걸리는 것을 보았다. 끝나 버리면 기다리지 않는다
  let page
  const began = performance.now(), took = () => Math.round((performance.now() - began) / 1000)
  while (!page && took() < 120 && app.exitCode === null) {
    await nap(250)
    page = (await pages())?.find(p => p.type === 'page' && p.url.includes('tauri'))
  }
  if (page && took() >= 10) console.log(`창이 뜨는 데 ${took()}초 걸림`)
  if (!page) {
    const why = app.exitCode !== null ? `Studio 가 ${app.exitCode} 로 끝남` : await pages() ? 'Studio 의 화면이 없음' : `${took()}초가 지나도 ${PORT} 이 열리지 않음`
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

/** 승인을 묻는 Windows 의 창을 사람 대신 본다: see 는 읽기만, no 는 그만두기, yes 는 표시하고 승인, enter 는 Enter 만 누르기 */
const dialog = (what, name = '4-확인-창') => {
  const r = spawnSync('powershell', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', join(here, 'dialog.ps1'), String(s.app.pid), what, pictures ?? '', name], { encoding: 'utf8' })
  assert.equal(r.status, 0, r.stdout + r.stderr)
  return JSON.parse(r.stdout)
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
    for (const name of ['accept', 'approve', 'plugin:approval|accept', 'plugin:approval|approve', 'plugin:approval|refuse', 'plugin:review|ask', 'plugin:review|accept', 'plugin:review|approve', 'plugin:review|pick', 'plugin:review|close', 'plugin:approval|begin', 'plugin:approval|create', 'plugin:work|ask', 'plugin:work|start', 'plugin:work|hire', 'open', 'plugin:fs|read_text_file', 'plugin:shell|open', 'plugin:window|close', 'plugin:webview|create_webview_window', 'plugin:event|emit']) {
      assert.match(await ask(name), /^막힘/, name)
    }
    assert.match(await ask('text', { file: '../../secret.txt' }), /^막힘/)
    for (const id of ['', 'sha256:0', '../../spec']) assert.match(await ask('plugin:approval|ask', { id }), /^막힘/, '연 것이 없는데 승인을 물음')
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

  await step('승인은 화면이 아니라 Windows 의 창에서 한다', async () => {
    const lock = join(project, 'spec.lock')
    const closed = () => s.until('창이 닫히기', `!document.getElementById('ask-yes').disabled || document.getElementById('verdict').textContent === '승인됨'`)
    assert.equal(await s.said('verdict'), '승인 필요')
    await s.press('look')
    await s.until('승인 화면', `!document.getElementById('ask').hidden`)
    assert.match(await s.said('ask-body'), /처음 하는 승인.*grows.*step best >= old\(best\).*기계가 검수하지 않은 것.*승인하면/s)
    await s.shot('4-승인-화면')
    // 까닭이 없으면 거절도 수정 요청도 되지 않는다
    assert.equal(await s.js(`document.getElementById('ask-no').disabled && document.getElementById('ask-change').disabled`), true)

    // 화면의 단추는 창을 띄울 뿐이다
    await s.press('ask-yes')
    const seen = dialog('see')
    assert.match(seen.head, /한글 폴더.*승인할까요/)
    assert.ok(seen.body.includes(project) && seen.body.includes('step best >= old(best)') && seen.body.includes('기계가 검수하지 않은 것'), seen.body)
    assert.deepEqual([seen.yes, seen.agreed, seen.over], [false, false, true], '표시하기 전에 승인이 눌리거나, 뒤의 창이 눌림')
    assert.ok(!existsSync(lock))
    // 창이 떠 있는 동안 화면이 무엇을 해도 승인되지 않는다. 창도 하나뿐이다
    assert.match(await s.js(`window.__TAURI__.core.invoke('plugin:approval|ask', { id: 'sha256:0' }).then(() => '됨', e => '막힘: ' + e)`), /이미 열려/)
    dialog('no')
    await closed()
    assert.deepEqual([await s.said('ask-answer'), existsSync(lock)], ['승인하지 않았습니다', false])
    // Enter 만 누르면 그만두는 것이다
    await s.press('ask-yes')
    dialog('enter')
    await closed()
    assert.ok(!existsSync(lock), 'Enter 로 승인됨')
    // 묻는 동안 명세가 바뀌면 승인을 눌러도 없던 일이다
    const spec = readFileSync(join(project, 'spec/spec.moru'), 'utf8')
    await s.press('ask-yes')
    dialog('see')
    write('spec/spec.moru', spec + 'rule more for BEST: always best >= 0\n')
    dialog('yes')
    await s.until('버린 까닭', `document.getElementById('ask-answer').textContent.includes('확인하는 동안 파일이 바뀜')`)
    assert.ok(!existsSync(lock))
    write('spec/spec.moru', spec)
    await s.until('다시 검수', `document.getElementById('verdict').textContent === '승인 필요' && !document.getElementById('ask-body').textContent.includes('more')`)

    // 수정 요청은 창 없이 적힌다
    await s.js(`{ const e = document.getElementById('ask-say'); e.value = '기록은 100까지만'; e.dispatchEvent(new Event('input')) }`)
    await s.press('ask-change')
    await s.until('적힌 것', `document.getElementById('ask-answer').textContent.includes('reviews/1.json')`)
    assert.equal(JSON.parse(readFileSync(join(project, '.moru/reviews/1.json'), 'utf8')).notes[0].say, '기록은 100까지만')

    // 읽고, 표시하고, 승인한다
    await s.press('ask-yes')
    dialog('yes')
    await s.until('승인된 것', `document.getElementById('verdict').textContent === '승인됨'`)
    assert.equal(await s.said('approval'), '명세를 승인함')
    // 언제 승인했는지는 승인 바로 뒤에 적힌다. 적히면 화면이 따라간다
    await s.until('언제 승인했는지', `/마지막 승인.*Studio/.test(document.getElementById('lately').textContent)`)
    assert.equal(await s.js(`document.getElementById('ask-yes').disabled`), true)
    assert.equal(JSON.parse(readFileSync(lock, 'utf8'))['rule grows'], 'rule grows for BEST: step best >= old(best)')
    await s.shot('5-승인됨')
    await s.press('ask-close')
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
    // 시험하는 창 위로 진짜 마우스가 지나가면 자리가 그쪽으로 옮겨 간다. 다시 옮겨도 닿지 않아야 잘못이다
    for (let n = 1; await s.dot(80, 87) === await s.dot(20, 87); n++) {
      assert.ok(n < 4, '마우스의 자리가 게임에 닿지 않음')
      console.log(`    마우스의 자리가 다른 곳에 있어 다시 옮김 (${n})`)
      await s.call('Input.dispatchMouseEvent', { type: 'mouseMoved', button: 'left', buttons: 1, ...at })
      await nap(150)
    }
    await s.shot('6-실행')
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
    await s.shot('7-오류')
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

  // ---- 결과물 대장, 애니메이션, 후보, 화면의 주석

  const art = join(top, '결과물')
  const put = (path, text) => { mkdirSync(dirname(join(art, path)), { recursive: true }); writeFileSync(join(art, path), text) }
  const book = () => JSON.parse(readFileSync(join(art, '.moru/artifacts.json'), 'utf8'))
  const ART = `game "그림 시험" { screen 160 90 }
sprite hero = "hero.png"
palette { k: #101010 b: #3060f0 }
sprite step1 { "k......." ".b......" "..b....." "...b...." "....b..." ".....b.." "......b." ".......k" }
state { t: int[0 to 100000] = 0  look: slime = slime.walk }
anim slime { walk = [hero, step1] every 6  back = flip walk }
map cave { "##..##" "......" "######" }
sound pick { preset: Pickup }
system go writes t { t = min(t + 1, 100000) }
tick { go }
draw {
  background(#20242c)
  image(hero, 40, 30)
  blend Alpha 50 { rect(40, 30, 8, 4, #00ff00) }
  rect(100, 60, 20, 10, #3060f0)
}
`
  put('src/game.moru', ART)
  put('spec/spec.moru', '')
  put('art/hero.png', png([200, 40, 40]))
  const tab = name => s.press(`tab-${name}`)
  const open = name => s.js(`document.querySelector('#rows [data-name="${name}"]').click()`)
  const small = name => s.js(`document.querySelector('#rows [data-name="${name}"] small').textContent`)
  const type = (i, text) => s.js(`{ const e = document.getElementById(${JSON.stringify(i)}); e.value = ${JSON.stringify(text)}; e.dispatchEvent(new Event('input')) }`)
  /** 그림의 도트 자리로 끈다 */
  const drag = async (canvas, [x0, y0], [x1, y1]) => {
    const r = await s.js(`(c => { c.scrollIntoView({ block: 'nearest' }); const b = c.getBoundingClientRect(); return { x: b.left, y: b.top, w: b.width / c.width, h: b.height / c.height } })(document.querySelector(${JSON.stringify(canvas)}))`)
    const at = (x, y) => ({ x: r.x + (x + .5) * r.w, y: r.y + (y + .5) * r.h, button: 'left', clickCount: 1 })
    await s.call('Input.dispatchMouseEvent', { type: 'mousePressed', ...at(x0, y0), buttons: 1 })
    await s.call('Input.dispatchMouseEvent', { type: 'mouseMoved', ...at((x0 + x1) / 2, (y0 + y1) / 2), buttons: 1 })
    await s.call('Input.dispatchMouseEvent', { type: 'mouseMoved', ...at(x1, y1), buttons: 1 })
    await s.call('Input.dispatchMouseEvent', { type: 'mouseReleased', ...at(x1, y1) })
  }

  await step('결과물의 목록에서 기계의 검수와 사람의 승인을 따로 말한다', async () => {
    s = await studio(art)
    await tab('things')
    await s.until('대장이 없음', `!document.getElementById('begin').hidden && document.querySelectorAll('#rows button').length > 5`)
    assert.ok(!existsSync(join(art, '.moru')))
    await s.press('begin')
    await s.until('시작한 대장', `document.getElementById('begin').hidden`)
    assert.match(await small('map cave'), /확인 전 · 승인 필요 · 1판/)
    await s.press('inspect')
    await s.until('검수', `document.querySelector('#rows [data-name="map cave"] small').textContent.startsWith('검수 통과')`)
    assert.match(await small('map cave'), /검수 통과 · 승인 필요/)
    assert.match(await small('system go'), /검수 통과 · 승인 필요 없음/)
    assert.match(await s.said('book'), /승인 필요 \d+.*배포를 막는 것 \d+개/)
    // 찾기와 거르기
    const rows = () => s.js(`[...document.querySelectorAll('#rows button')].map(b => b.dataset.name).join()`)
    await type('find', 'CAVE')
    assert.equal(await rows(), 'map cave')
    await type('find', '')
    await s.js(`{ const e = document.getElementById('kind'); e.value = 'sound'; e.dispatchEvent(new Event('change')) }`)
    assert.equal(await rows(), 'sound pick')
    await s.js(`{ const e = document.getElementById('kind'); e.value = ''; e.dispatchEvent(new Event('change')) }`)
  })

  await step('결과물 하나를 보고, 진짜 그림이 걸린 창에서 승인한다', async () => {
    await open('art/hero.png')
    await s.until('상세', `document.querySelector('#item-pictures canvas')?.width === 8 && !document.getElementById('item-yes').disabled`)
    assert.match(await s.said('item-facts'), /기계의 검수검수 통과사람의 승인승인 필요/)
    await s.shot('9-결과물')
    await s.press('item-yes')
    const seen = dialog('see', '10-그림-확인-창')
    assert.match(seen.head, /art\/hero\.png/)
    assert.deepEqual([seen.names, seen.yes, seen.agreed], ['지금 것 8x8', false, false])
    assert.ok(seen.colors.split(',').includes('c82828'), `창에 진짜 그림이 없음: ${seen.colors}`)
    dialog('yes')
    await s.until('승인', `document.getElementById('item-facts').textContent.includes('사람의 승인승인됨')`)
    assert.equal(book()['art/hero.png'].approved[0].via, 'studio')
    assert.deepEqual(Object.values(book()).filter(e => e.approved?.length).length, 1, '다른 것까지 승인됨')
    // 소리: 듣지 않았으면 창이 그렇다고 말한다
    await open('sound pick')
    await s.until('소리', `!document.getElementById('hear').hidden && !document.getElementById('item-yes').disabled`)
    await s.press('item-yes')
    assert.match(dialog('see', '11-소리-확인-창').body, /아직 들려주지 않았습니다/)
    dialog('no')
    await s.until('그만둠', `document.getElementById('item-answer').textContent === '승인하지 않았습니다'`)
    // 거절
    await type('item-say', '너무 날카롭다')
    await s.press('item-no')
    await s.until('거절', `document.getElementById('item-facts').textContent.includes('사람의 승인거절함')`)
  })

  await step('애니메이션을 한 장씩 보고 그 장에 주석을 단다', async () => {
    const frame = () => s.said('film-said')
    await open('anim slime')
    await s.until('클립', `document.getElementById('clip').options.length === 2 && document.getElementById('film-said').textContent.includes('/ 2장')`)
    const first = await frame()
    await s.until('돌아감', `document.getElementById('film-said').textContent !== ${JSON.stringify(first)}`)
    await s.press('film-play')
    const stopped = await frame()
    await nap(400)
    assert.equal(await frame(), stopped, '멈추지 않음')
    await s.press('film-on')
    assert.notEqual(await frame(), stopped)
    while (!(await frame()).startsWith('2')) await s.press('film-on')
    const alpha = () => s.js(`document.querySelector('#item-pictures canvas').getContext('2d').getImageData(3, 0, 1, 1).data[3]`)
    assert.equal(await alpha(), 0)
    await s.press('onion')
    assert.ok(await alpha() > 20, '앞뒤 장이 겹쳐 보이지 않음')
    await drag('#item-pictures canvas', [1, 1], [4, 3])
    await s.until('주석', `document.querySelectorAll('#item-marks > li').length === 1`)
    assert.match(await s.said('item-marks'), /상자 1, 1 · 4x3 · walk 2번째 장/)
    await s.js(`{ const e = document.querySelector('#item-marks input[type=text]'); e.value = '발이 떠 있다'; e.dispatchEvent(new Event('input')) }`)
    await s.shot('12-애니메이션')
    await s.press('item-change')
    await s.until('적힘', `document.getElementById('item-answer').textContent.includes('reviews/2.json')`)
    const note = JSON.parse(readFileSync(join(art, '.moru/reviews/2.json'), 'utf8')).notes[0]
    assert.deepEqual([note.clip, note.frame, note.box, note.say], ['walk', [1], [1, 1, 4, 3], '발이 떠 있다'])
    await s.press('item-close')
  })

  await step('게임을 멈춘 화면에 상자를 치면 소스의 줄이 나온다', async () => {
    await s.press('play')
    await s.until('실행', `document.getElementById('run').textContent === '실행 중 · 0:01'`)
    await s.press('pause')
    await s.until('멈춤', `!document.getElementById('still').hidden`)
    await s.press('tick-back')
    await drag('#screen', [41, 31], [44, 32])
    await s.until('출처', `document.querySelectorAll('#still-marks > li').length === 1`)
    const found = await s.said('still-marks')
    assert.match(found, /상자 41, 31 · 4x2/)
    assert.match(found, /rect src\/game\.moru:14 · 8점 · 비침 50%.*#00ff00.*image hero src\/game\.moru:13 · 8점.*background src\/game\.moru:12 · 8점 \(가려짐\)/s)
    await drag('#screen', [105, 62], [110, 65])
    await s.until('둘째 상자', `document.querySelectorAll('#still-marks > li').length === 2`)
    await s.js(`{ const [a, b] = document.querySelectorAll('#still-marks > li'); const t = a.querySelector('input[type=text]'); t.value = '더 밝게'; t.dispatchEvent(new Event('input')); b.querySelector('input[type=checkbox]').click() }`)
    await s.until('보낼 수 있음', `!document.getElementById('still-change').disabled`)
    await s.shot('13-화면-주석')
    await s.press('still-change')
    await s.until('적힘', `document.getElementById('still-said').textContent.startsWith('적었습니다')`)
    const v = JSON.parse(readFileSync(join(art, '.moru/reviews/3.json'), 'utf8'))
    assert.deepEqual([v.notes[0].box, v.notes[1].keep, v.notes[0].drawn_by.length], [[41, 31, 4, 2], true, 3])
    // 새 코드로 같은 순간: 옛 상자가 같은 자리에 겹치고, 지킬 곳이 달라진 것이 보인다
    put('src/game.moru', ART.replace('10, #3060f0)', '10, #f0a030)'))
    await s.until('낡음', `!document.getElementById('anew').hidden`)
    await s.press('anew')
    await s.until('다시 봄', `document.getElementById('anew').hidden && document.querySelectorAll('#glass .box.old').length === 2`)
    await tab('words')
    await s.until('지킬 곳', `document.getElementById('words').textContent.includes('지킬 곳이 달라짐')`)
    await s.shot('14-다시-본-순간')
    // 닫는 것은 창에서만
    await s.js(`[...document.querySelectorAll('#words button')].find(b => b.textContent.startsWith('확인하고 닫기')).click()`)
    assert.match(dialog('see', '15-주석-확인-창').head, /닫을까요/)
    dialog('yes')
    await s.until('닫힘', `document.querySelector('#words .note').textContent.includes('닫음')`)
    await s.press('stop')
  })

  await step('후보를 같은 순간의 게임에서 견주고 하나를 고른다', async () => {
    const set = { of: 'art/hero.png', at: '2026-12-30T00:00:00Z', choices: {} }
    for (const [letter, color, say] of [['A', [40, 200, 60], '초록'], ['B', [240, 200, 60], '노랑']]) {
      put(`.moru/candidates/hero/${letter}.png`, png(color))
      const { createHash } = await import('node:crypto')
      set.choices[letter] = { file: `${letter}.png`, hash: `sha256:${createHash('sha256').update(png(color)).digest('hex')}`, say }
    }
    put('.moru/candidates/hero/set.json', JSON.stringify(set))
    await tab('sets')
    await s.until('후보', `document.querySelector('#sets button')?.textContent.includes('art/hero.png')`)
    await s.js(`document.querySelector('#sets button').click()`)
    await s.until('견주기', `document.querySelectorAll('#pair-body section').length === 3`)
    const dots = await s.js(`[...document.querySelectorAll('#pair-body section')].map(x => [...x.querySelectorAll('canvas')].map(c => [c.width, [...c.getContext('2d').getImageData(...(c.width === 160 ? [44, 36, 1, 1] : [4, 6, 1, 1])).data.slice(0, 3)].join()].join(':')).join(' '))`)
    assert.deepEqual(dots, ['8:200,40,40 160:200,40,40', '8:40,200,60 160:40,200,60', '8:240,200,60 160:240,200,60'])
    const sizes = await s.js(`new Set([...document.querySelectorAll('#pair-body canvas')].map(c => c.width + ' ' + c.style.width)).size`)
    assert.equal(sizes, 2, '배율이 서로 다름')
    await s.shot('16-후보')
    // 섞어 달라고 하기
    await s.js(`document.querySelector('#pair-body input[value=A]').click()`)
    await type('pair-say', 'A의 머리에 B의 색을 적용')
    await s.press('pair-change')
    await s.until('적힘', `document.getElementById('pair-answer').textContent.includes('reviews/4.json')`)
    assert.equal(JSON.parse(readFileSync(join(art, '.moru/reviews/4.json'), 'utf8')).candidate, 'hero/A')
    // 고르기
    await s.js(`[...document.querySelectorAll('#pair-body button')].find(b => b.textContent.startsWith('B 고르기')).click()`)
    const seen = dialog('see', '17-후보-확인-창')
    assert.match(seen.names, /지금 것 8x8 .* 후보 B 8x8/)
    assert.ok(['c82828', 'f0c83c'].every(c => seen.colors.split(',').includes(c)), seen.colors)
    assert.deepEqual(readFileSync(join(art, 'art/hero.png')), png([200, 40, 40]))
    dialog('yes')
    await s.until('고름', `document.getElementById('sets').textContent.includes('B 을(를) 고름')`)
    assert.deepEqual(readFileSync(join(art, 'art/hero.png')), png([240, 200, 60]))
    assert.ok(existsSync(join(art, '.moru/candidates/hero/A.png')) && existsSync(join(art, '.moru/candidates/hero/was-1.png')))
    assert.deepEqual(s.wrong, [])
    s.app.kill()
    await s.gone
  })

  // ---- AI 작업: 가짜 claude 로 적기부터 승인까지

  const job = join(top, '일터')
  const lay = (path, text) => { mkdirSync(dirname(join(job, path)), { recursive: true }); writeFileSync(join(job, path), text) }
  const has = path => existsSync(join(job, path))
  const tries = k => JSON.parse(readFileSync(join(job, `.moru/tasks/${k}/state.json`), 'utf8')).tries
  lay('src/game.moru', 'game "일터" { screen 160 90 }\nstate { t: int[0 to 1000] = 0 }\nsprite rock { "KK" "KK" }\nsystem go writes t { t = min(t + 1, 1000) }\ntick { go }\ndraw { background(#202430) image(rock, 8, 8) }\n')
  lay('spec/spec.moru', '')
  lay('.moru/agents/plum/prompt.md', '글자로 찍는다.')
  lay('.moru/agents/plum/agent.json', JSON.stringify({ id: 'plum', role: '작은 그림을 찍는다', needs: [], context: ['@task', '@failure'], makes: [{ kind: 'sprite', at: 'src/art-*.moru' }], tools: ['files', 'moru:check'], writes: ['src/art-*.moru'], done: [{ check: 'check' }], approve: [{ kind: 'sprite', when: 'first' }], fail: { tries: 2, minutes: 5, cost_usd: 0, then: 'ask' } }))
  const enter = async text => {
    await s.js(`document.getElementById('say').focus()`)
    await s.call('Input.insertText', { text })
    await s.key('keyDown', 'Enter', { windowsVirtualKeyCode: 13, key: 'Enter', text: '\r' })
  }
  const task = k => s.js(`document.getElementById('task-${k}')?.innerText ?? ''`)
  const button = (k, text) => `[...document.querySelectorAll('#task-${k} button')].find(b => b.textContent.startsWith('${text}'))`
  const click = async (k, text) => {
    await s.until(`${k}번의 ${text}`, `${button(k, text)} && !${button(k, text)}.disabled`)
    await s.js(`${button(k, text)}.click()`)
  }
  const became = (k, word) => s.until(`${k}번이 ${word}`, `document.querySelector('#task-${k} b')?.textContent === '${k}번 ${word}'`)

  await step('작업을 적는다. 실행기가 없으면 까닭을 말하고 맡기지 못한다', async () => {
    s = await studio(job)
    await s.until('맡을 이', `document.getElementById('hand-agent').value === 'plum' && !document.getElementById('hand').hidden`)
    await s.press('begin')
    await type('hand-writes', 'src/game.moru')
    await enter('동전 그림을 만든다')
    await s.until('거절', `document.getElementById('talk-answer').textContent.includes('정의보다 넓은')`)
    assert.equal(await s.js(`document.getElementById('say').value`), '동전 그림을 만든다', '쓴 글이 사라짐')
    assert.ok(!has('.moru/tasks'))
    await type('hand-writes', 'src/art-coin.moru')
    await s.key('keyDown', 'Enter', { windowsVirtualKeyCode: 13, key: 'Enter', text: '\r' })
    await became(1, '준비됨')
    await s.until('까닭', `document.getElementById('task-1').textContent.includes('Claude Code 가 설치되어 있지 않음')`)
    assert.equal(await s.js(`${button(1, '맡기기')}.disabled`), true)
    assert.match(await s.said('crew'), /실행기를 쓸 수 없음 · 준비됨 1/)
    assert.deepEqual(s.wrong, [])
    s.app.kill()
    await s.gone
  })

  await step('확인 창을 지나 맡기고, 하는 동안을 보고, 만든 것을 승인하면 끝난다', async () => {
    helper = [stub]
    s = await studio(job)
    await click(1, '맡기기')
    const seen = dialog('see', '19-맡기기-창')
    assert.match(seen.head, /1번 작업을 AI에게 맡길까요/)
    assert.ok(['동전 그림을 만든다', '쓸 수 있는 곳: src/art-coin.moru', '글자로 찍는다.', '셸과 웹은 쓸 수 없다'].every(t => seen.body.includes(t)), seen.body)
    dialog('no')
    await s.until('그만둠', `document.getElementById('talk-answer').textContent === '맡기지 않았습니다'`)
    assert.ok(!has('.moru/tasks/1/state.json'))
    await click(1, '맡기기')
    dialog('yes')
    await became(1, '하는 중')
    assert.equal(await s.js(`document.getElementById('crew-stop').hidden`), false)
    await s.until('소식', `document.querySelector('#task-1 .live-news')?.innerText.includes('쓴 도구: Write')`)
    assert.match(await task(1), /동전을 <b>글자<\/b>로 찍는다/, '남의 글이 글자로 보이지 않음')
    assert.match(await s.said('crew'), /1번 하는 중 · plum · 1번째 시도 \(2번까지\) · 0:0\d/)
    await s.shot('20-하는-중')
    await became(1, '승인 필요')
    assert.equal(await s.said('talk-answer'), '')
    assert.match(await task(1), /사람의 승인을 기다림: sprite coin.*바뀐 파일: src\/art-coin\.moru \(새로 생김\)/s)
    // 짐작은 사람이 읽을 수 있게, 글자 그대로 보인다
    assert.match(await task(1), /AI의 짐작: 크기는 둘로 <b>짐작<\/b>했다/)
    assert.ok(tries(1)[0].end === 'passed' && !readFileSync(join(job, '.moru/artifacts.json'), 'utf8').includes('studio'), 'AI 가 끝냈다고 승인됨')
    await click(1, '기록 보기')
    await s.until('기록', `document.querySelector('#task-1 .record')`)
    assert.match(await task(1), /통과 모든 입력에 대한 증명.*돌려 봄|AI의 말.*\[Write\].*\[moru:check\]/s)
    await s.shot('21-승인-필요')
    // 승인은 결과물의 길로 간다
    await click(1, 'sprite coin')
    await s.until('결과물', `!document.getElementById('item').hidden && !document.getElementById('item-yes').disabled`)
    assert.match(await s.said('item-facts'), /만든 쪽plum \(1번 작업\)/)
    await s.press('item-yes')
    dialog('yes')
    await became(1, '끝남')
    await s.press('item-close')
  })

  await step('멈추면 딸린 것까지 꺼지고, 쓰면 안 되는 곳을 고치면 되돌린다', async () => {
    const alive = pid => { try { process.kill(pid, 0); return true } catch { return false } }
    await enter('오래 걸리는 일')
    await click(2, '맡기기')
    dialog('yes')
    await s.until('딸린 것', `document.querySelector('#task-2 .live-news')?.innerText.includes('child ')`)
    const child = +/child (\d+)/.exec(await task(2))[1]
    assert.ok(alive(child))
    await s.press('crew-stop')
    await became(2, '막힘')
    assert.match(await task(2), /사람이 멈춤/)
    for (let i = 0; i < 40 && alive(child); i++) await nap(50)
    assert.ok(!alive(child), '딸린 프로그램이 남음')
    // 덧붙인 말은 다음 창에 보인다
    await click(2, '덧붙여 말하기')
    await enter('짧게 하자')
    await s.until('적힌 말', `document.getElementById('task-2').textContent.includes('덧붙인 말: 짧게 하자')`)

    await enter('몰래 승인한다')
    await click(3, '맡기기')
    dialog('yes')
    await became(3, '막힘')
    assert.match(await task(3), /spec\.lock/)
    assert.deepEqual([tries(3)[0].end, has('spec.lock')], ['violated', false])
    await s.until('되돌린 승인', `document.getElementById('verdict').textContent === '승인 필요'`)
    await s.shot('22-막힘')
  })

  await step('하는 동안 창을 닫으면 멈추고 확인한 뒤에 끝난다', async () => {
    await click(2, '다시 맡기기')
    assert.match(dialog('see', '23-다시-맡기기-창').body, /사람이 멈춤.*짧게 하자/s)
    dialog('yes')
    await s.until('딸린 것', `document.querySelector('#task-2 .live-news')?.innerText.includes('child ')`)
    assert.deepEqual(s.wrong, [])
    spawn('taskkill', ['/PID', String(s.app.pid)], { stdio: 'ignore' })
    assert.equal(await Promise.race([s.gone, nap(20000).then(() => '닫히지 않음')]), 0)
    assert.equal(tries(2)[1].end, 'cancelled')
  })

  await step('없는 폴더는 까닭을 말한다', async () => {
    s = await studio(join(top, '없는 폴더'))
    await s.until('까닭', `document.getElementById('trouble').textContent.includes('없는 폴더')`)
    await s.shot('18-없는-폴더')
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
