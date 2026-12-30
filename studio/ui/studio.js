// Studio 의 화면. 상태는 모두 Rust 쪽(desk)에 있다. 여기서는 받은 상태를 그리고, 사람의 손짓을 넘긴다.
// 프로젝트의 글은 남이 쓴 것일 수 있으므로 늘 글자로만 넣는다 (innerHTML 을 쓰지 않는다).

import { $, answered, cover, invoke, put } from './page.js'
import { answers } from './answers.js'
import { crew, news, speak } from './crew.js'
import { pairs } from './pair.js'
import { still } from './still.js'
import { things } from './things.js'
import { said } from './words.js'

const canvas = $('screen')

// ---- 상태

let state = {}

function show(s) {
  const was = state
  state = s
  const { project, run, check } = s
  put('name', project?.name ?? '')
  put('dir', project?.dir ?? '')
  put('trouble', s.trouble ?? '')
  $('empty').hidden = !!project
  canvas.hidden = !project
  files(project?.files ?? [])
  if (project?.dir !== was.project?.dir) shut()
  for (const part of [answers, things, pairs, said, still, crew]) part(s)
  answered(s.answer)

  const on = run.is === 'on', looking = run.is === 'still'
  $('play').disabled = !project || on
  $('stop').disabled = !on && !looking
  $('again').disabled = !on
  $('pause').disabled = !project || looking
  canvas.classList.toggle('dim', !on && !looking)
  if (on && was.run?.is !== 'on') seconds = 0
  ran()

  const [text, kind] = checked(project, check)
  put('check', text, kind)
  put('approval', project ? approved(check?.spec) : '—')
  problems(run, check)
  hint()
}

let seconds = 0

function ran() {
  const { project, run, stale, unsaved } = state
  const clock = `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, '0')}`
  let text = { off: '꺼져 있음', on: `실행 중 · ${clock}`, still: '멈추고 살펴보는 중', broken: `멈춤 · 돌리는 중에 규칙이나 안전 검사가 깨짐 (${run.tick}틱)`, failed: `돌리지 못함 · ${run.why}` }[run.is]
  if (stale) text += run.is === 'still' ? ' · 파일이 바뀌었습니다. 새 코드로 다시 보기를 누르면 같은 순간을 다시 봅니다' : ' · 파일이 바뀌었습니다. 다시 시작하면 새 코드로 돕니다'
  if (unsaved) text += ` · 저장 파일을 쓰지 못함: ${unsaved}`
  put('run', project ? text : '—', run.is === 'broken' || run.is === 'failed' ? 'bad' : '')
}

// 기계가 확인한 것만 말한다. 빠른 검수는 최종 판정이 아니다
function checked(project, c) {
  if (!project) return ['—']
  if (!c) return ['검수하는 중…']
  if (c.status === 'INVALID') return [`소스를 읽을 수 없음 · 오류 ${c.errors.length}개`, 'bad']
  const { proved, obligations } = c.proof, good = c.scenarios.filter(s => s.ok).length
  let text = `증명 ${proved}/${obligations} · 시나리오 ${good}/${c.scenarios.length}`
  if (c.axioms.length) text += ` · 증명 없이 믿는 것 ${c.axioms.length}개`
  if (c.status === 'FAILED') return [`${text} · 문제 ${c.errors.length}개`, 'bad']
  return [`${text} · 빠른 검수 통과 (목표와 퍼징까지 보는 최종 판정은 moru check)`, 'good']
}

function approved(spec) {
  if (!spec) return '알 수 없음 (소스를 읽어야 견줄 수 있음)'
  return { 승인됨: '명세를 승인함', 미승인: '명세를 아직 승인하지 않음' }[spec.state] ?? `승인한 뒤에 명세가 바뀜 (${spec.changes.length}곳)`
}

function problems(run, check) {
  const list = [...(run.what ? [run.what] : []), ...(check?.errors ?? []), ...(check?.warnings ?? []).map(w => ({ ...w, warn: true }))]
  const item = d => {
    const li = document.createElement('li'), b = document.createElement('b'), p = document.createElement('p')
    b.textContent = [d.code, d.at].filter(Boolean).join('  ')
    const more = [d.source, d.unit, d.context, d.counterexample && `반례 ${JSON.stringify(d.counterexample)}`, d.hint].filter(Boolean)
    p.textContent = more.join('\n')
    li.append(b, ' ', d.message ?? d.what, p)
    li.className = d.warn ? 'warn' : ''
    return li
  }
  $('problems').replaceChildren(...list.map(item))
  $('notes').hidden = !list.length
}

// ---- 파일

function files(names) {
  const list = $('files')
  if ([...list.children].map(li => li.textContent).join('\n') === names.join('\n')) return
  list.replaceChildren(...names.map(name => {
    const li = document.createElement('li'), b = document.createElement('button')
    b.textContent = name
    b.onclick = () => read(name)
    li.append(b)
    return li
  }))
}

const mark = name => { for (const b of $('files').querySelectorAll('button')) b.toggleAttribute('aria-current', b.textContent === name) }

async function read(name) {
  const text = await invoke('text', { file: name }).catch(e => String(e))
  $('title').textContent = name
  $('text').textContent = text
  $('lines').textContent = text.split('\n').map((_, i) => i + 1).join('\n')
  $('sheet').scrollTop = 0
  cover('paper')
  mark(name)
}
function shut() {
  cover()
  mark()
}

// ---- 왼쪽의 탭

const tabs = [...$('tabs').children]
function tab(to) {
  for (const t of tabs) {
    t.setAttribute('aria-selected', t === to)
    t.tabIndex = t === to ? 0 : -1
    $(t.getAttribute('aria-controls')).hidden = t !== to
  }
}
tabs.forEach((t, i) => {
  t.onclick = () => tab(t)
  t.onkeydown = e => {
    const by = { ArrowLeft: -1, ArrowRight: 1 }[e.key]
    if (!by) return
    const to = tabs[(i + by + tabs.length) % tabs.length]
    tab(to)
    to.focus()
  }
})
tab(tabs[0])

// ---- 미리보기: 화면 갱신마다 가장 새 장을 하나 받아 그린다 (docs/STUDIO_ARCHITECTURE.md)

const pen = canvas.getContext('2d', { alpha: false, desynchronized: true })
const refresh = () => new Promise(requestAnimationFrame)

async function watch() {
  for (let last = 0; ;) {
    const bytes = await invoke('frame', { after: last })
    if (bytes.byteLength) {
      const [number, tick, w, h] = new Uint32Array(bytes, 0, 4)
      if (canvas.width !== w || canvas.height !== h) {
        [canvas.width, canvas.height] = [w, h]
        fit()
      }
      pen.putImageData(new ImageData(new Uint8ClampedArray(bytes, 16), w, h), 0, 0)
      last = number
      const now = Math.floor(tick / (state.run?.fps ?? 60))
      if (now !== seconds && state.run?.is === 'on') {
        seconds = now
        ran()
      }
    }
    await refresh()
  }
}

// 모니터의 점에 딱 맞는 배수로 키운다. 그래야 점들의 크기가 고르다
function fit() {
  const box = $('stage').getBoundingClientRect(), dot = devicePixelRatio
  const most = Math.min((box.width - 20) * dot / canvas.width, (box.height - 20) * dot / canvas.height)
  const k = (most >= 1 ? Math.floor(most) : Math.max(most, .1)) / dot
  canvas.style.width = `${canvas.width * k}px`
  canvas.style.height = `${canvas.height * k}px`
}
new ResizeObserver(fit).observe($('stage'))

// ---- 입력: 게임 화면에 초점이 있을 때만. `moru run` 과 같은 키다

const KEYS = { ArrowLeft: 0, ArrowRight: 1, ArrowUp: 2, ArrowDown: 3, KeyZ: 4, Space: 4, KeyX: 5, Enter: 6, ShiftLeft: 7, ShiftRight: 7, mouse: 8 }
const held = new Set()
let mouse = [0, 0], moved = false
// 늦게 닿은 옛것을 가려낼 순서. 화면을 다시 불러도 이어서 커진다
let order = Date.now()

function press() {
  const keys = [...held].reduce((all, k) => all | 1 << KEYS[k], 0)
  invoke('press', { order: ++order, keys, x: mouse[0], y: mouse[1] })
}
function hold(key, down) {
  if (held.has(key) === down) return
  down ? held.add(key) : held.delete(key)
  press()
}
function hint() {
  const on = state.run?.is === 'on', here = document.activeElement === canvas
  $('hint').textContent = !on ? '' : here ? '방향키 · Z(A) · X(B) · Enter(Start) · Shift(Select) · 마우스 — Tab 으로 나갑니다' : '게임 화면을 누르면 키보드로 조종합니다'
}

canvas.addEventListener('keydown', e => {
  if (!(e.code in KEYS) || e.ctrlKey || e.altKey || e.metaKey) return
  e.preventDefault()
  hold(e.code, true)
})
canvas.addEventListener('keyup', e => hold(e.code, false))
canvas.addEventListener('focus', hint)
canvas.addEventListener('blur', () => {
  // 초점을 잃으면 떼는 것을 볼 수 없으므로 모두 뗀 것으로 한다
  if (held.size) {
    held.clear()
    press()
  }
  hint()
})
canvas.addEventListener('pointerdown', e => {
  // 멈추고 살펴볼 때의 끌기는 상자를 치는 것이다 (still.js)
  if (e.button !== 0 || state.run?.is !== 'on') return
  canvas.setPointerCapture(e.pointerId)
  hold('mouse', true)
})
for (const end of ['pointerup', 'pointercancel']) canvas.addEventListener(end, e => e.button === 0 && hold('mouse', false))
addEventListener('pointermove', e => {
  const box = canvas.getBoundingClientRect()
  if (!box.width) return
  const at = (v, from, size, n) => Math.min(Math.max(Math.floor((v - from) * n / size), 0), n - 1)
  const to = [at(e.clientX, box.left, box.width, canvas.width), at(e.clientY, box.top, box.height, canvas.height)]
  if (moved || to[0] === mouse[0] && to[1] === mouse[1]) return void (mouse = to)
  mouse = to
  moved = true
  requestAnimationFrame(() => {
    moved = false
    press()
  })
})

// ---- 단추

const start = async () => {
  shut()
  await invoke('run')
  canvas.focus()
}
$('choose').onclick = () => invoke('choose')
$('play').onclick = $('again').onclick = start
$('stop').onclick = () => invoke('stop')
$('close').onclick = shut
addEventListener('contextmenu', e => { if (!e.target.closest('textarea, input, pre, .read, #said, #notes, #dir, #words')) e.preventDefault() })

// ---- 적는 자리: 새 작업이나, 작업에 덧붙이는 말 (crew.js)

$('say').addEventListener('keydown', e => {
  // 한글을 조합하는 중의 Enter 는 글자를 끝맺는 것이지 보내는 것이 아니다
  if (e.key !== 'Enter' || e.shiftKey || e.isComposing || e.keyCode === 229) return
  e.preventDefault()
  const text = $('say').value.trim()
  if (!text) return
  // 적히지 않았으면 쓴 글을 돌려준다
  $('say').value = ''
  speak(text).catch(e => {
    put('talk-answer', String(e), 'bad')
    if (!$('say').value) $('say').value = text
  })
})

await window.__TAURI__.event.listen('state', e => show(e.payload))
await window.__TAURI__.event.listen('live', e => news(e.payload))
show(await invoke('state'))
watch()
