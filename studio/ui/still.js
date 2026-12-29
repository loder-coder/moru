// 멈추고 살펴보기: 게임을 멈춘 순간의 화면에 상자를 치고 주석을 단다. 무엇이 그렸는지는 엔진이 답한다.

import { $, cover, el, put, review } from './page.js'
import { boxes, drag, Marks } from './pictures.js'

const glass = $('glass')
let run = null, book = null, on = false, tick = -1

const marks = new Marks('still-marks', all => {
  if (all) overlay()
  ready()
})

/** 지금 보는 순간에 달린 옛 주석들. 같은 씨앗과 입력과 틱이면 새 코드에서도 같은 자리에 겹쳐 보인다 */
function olds() {
  const m = run?.moment
  if (!m) return []
  return (book?.reviews ?? []).filter(r => r.moment && ['seed', 'input', 'tick', 'save'].every(k => (r.moment[k] ?? '') === (m[k] ?? '')))
    .flatMap(r => r.notes.filter(n => n.box && n.state !== 'closed').map(n => ({ area: n.box, name: `${r.review}.${n.n}`, keep: n.keep, old: true })))
}
const overlay = () => boxes(glass, on ? [...olds(), ...marks.all.map((m, i) => ({ area: m.box, name: i + 1, keep: m.keep }))] : [])

export function still(s) {
  const was = on
  ;[run, book, on] = [s.run, s.book, s.run.is === 'still']
  $('still').hidden = !on
  if (!on) {
    if (was) marks.clear()
    return overlay()
  }
  // 다른 순간으로 가면 상자는 그 순간의 것이 아니다
  if (tick !== run.tick || !was) marks.clear()
  tick = run.tick
  if (!was) cover()
  $('tick').max = run.last
  if (document.activeElement !== $('tick') || !busy) $('tick').value = run.tick
  put('tick-said', `${run.tick} / ${run.last}틱 (${(run.tick / run.fps).toFixed(2)}초)${run.review ? ` · ${run.review}번 답의 순간` : ''}`)
  $('tick-back').disabled = run.tick === 0
  $('tick-on').disabled = run.tick === run.last
  $('anew').hidden = !s.stale
  names()
  overlay()
  ready()
}

/** 고를 수 있는 대상: 상자를 그린 것들을 위에, 나머지를 아래에 */
function names() {
  const made = [...new Set(marks.all.flatMap(m => m.made ?? []))]
  const rows = (book?.rows ?? []).filter(r => r.ask).map(r => r.name)
  const all = [...made.filter(n => rows.includes(n)), ...rows.filter(n => !made.includes(n))]
  const list = $('still-of'), now = list.value
  if ([...list.options].map(o => o.value).join('\n') === all.join('\n')) return
  list.replaceChildren(...all.map(n => el('option', { value: n, textContent: made.includes(n) ? `${n} (상자 안)` : n })))
  list.value = marks.picked && all.includes(now) ? now : all[0] ?? ''
}
$('still-of').onchange = () => { marks.picked = true }

function ready() {
  $('still-change').disabled = $('still-no').disabled = !marks.ready || !$('still-of').value || !$('anew').hidden
}

const tell = (text, kind = '') => put('still-said', text, kind)

drag(glass, () => on, async box => {
  const found = await review('point', { area: box }).catch(e => (tell(String(e), 'bad'), null))
  if (!found) return
  const line = o => el('li', {}, el('b', { textContent: `${o.draw}${o.of ? ` · ${o.of}` : ''}` }), ` ${o.at} · ${o.pixels}점${o.visible ? '' : ' (가려짐)'}${o.blend ? ` · 비침 ${o.blend.strength}%` : ''}${o.times ? ` · ${o.times}칸` : ''}`, o.source ? el('code', { textContent: o.source }) : null)
  marks.add({ box, made: found.flatMap(o => o.made), drawn: [el('details', { open: found.length < 7 }, el('summary', { textContent: `이 상자를 그린 것 ${found.length}가지 (위에서부터)` }), el('ul', {}, ...found.map(line)))] })
  names()
  tell('')
})

const send = answer => async () => {
  const id = book.rows.find(r => r.name === $('still-of').value)?.ask.id
  await review('note', { id, answer, notes: marks.send(), still: true }).then(() => {
    marks.clear()
    tell('적었습니다. 왼쪽의 [남긴 말]에 있습니다.', 'good')
  }, e => tell(String(e), 'bad'))
}
$('still-change').onclick = send('change')
$('still-no').onclick = send('reject')

// 끄는 동안에는 마지막 자리로만 간다
let busy = false, want = null
async function go(to) {
  want = to
  if (busy) return
  busy = true
  while (want !== null) {
    const t = want
    want = null
    await review('goto', { tick: t }).catch(e => tell(String(e), 'bad'))
  }
  busy = false
}
$('tick').oninput = () => go(+$('tick').value)
$('tick-back').onclick = () => go(run.tick - 1)
$('tick-on').onclick = () => go(run.tick + 1)
$('anew').onclick = () => review('visit', { review: null }).catch(e => tell(String(e), 'bad'))
$('pause').onclick = () => review('still').catch(e => put('trouble', String(e)))

/** 옛 답의 순간을 지금의 코드로 연다 */
export const visit = k => review('visit', { review: k }).then(() => cover())
