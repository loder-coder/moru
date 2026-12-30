// 결과물 대장: 왼쪽의 목록과, 하나를 고르면 가운데에 뜨는 자세한 것. 그림이면 돌려 보고, 소리면 들어 보고, 옛 버전과 견준다.
//
// 기계의 검수와 사람의 승인은 늘 따로 적는다. 승인 단추는 Windows 의 확인 창을 청할 뿐이다.

import { $, asked, cover, el, put, review, VIA, when, words } from './page.js'
import { boxes, drag, Marks, scale, unpack } from './pictures.js'

let book = {}, open = null, seen = '', more = null, asking = false
let rows = '', kinds = ''

const drawable = n => /^(art\/|sprite |anim )/.test(n)
const audible = n => /^(sound|music) /.test(n)
const row = () => book.rows?.find(r => r.name === open)
const kind = k => book.kinds?.find(x => x[0] === k)?.[1] ?? k
const two = r => words(r).map(([textContent, className]) => el('span', { textContent, className }))

export function things({ project, book: b }) {
  book = b
  const all = b.rows ?? [], count = f => all.filter(f).length
  const wait = count(r => r.approved === false), bad = count(r => r.failed), old = count(r => r.state === 'stale'), fresh = count(r => r.state === 'changed')
  $('tab-things').textContent = wait && b.begun ? `결과물 ${wait}` : '결과물'
  const parts = [wait && `승인 필요 ${wait}`, bad && `검수 실패 ${bad}`, old && `낡음 ${old}`, fresh && `바뀜 ${fresh}`].filter(Boolean)
  const said = !project ? '—' : b.trouble ?? (b.loading ? '셈하는 중…' : !b.begun ? '대장을 쓰지 않음 (왼쪽의 결과물 탭에서 시작합니다)' : `${all.length}개 · ${parts.join(' · ') || '모두 승인됨'}${b.waiting ? ` · 배포를 막는 것 ${b.waiting}개` : ''}`)
  put('book', b.busy ? `${said} · 전체 검수하는 중…` : said, b.trouble || bad ? 'bad' : '')
  put('book-said', !project ? '' : b.trouble ?? (b.begun ? '' : '대장을 시작하면 결과물마다 버전과 승인을 적고, 승인하지 않은 것이 있으면 배포를 막습니다. 시작하는 것은 아무것도 승인하지 않습니다.'), 'soft')
  $('begin').hidden = !project || b.begun !== false
  $('inspect').disabled = !project || b.busy || b.loading
  $('inspect').textContent = b.busy ? '검수하는 중…' : '전체 검수하기'
  $('find').hidden = $('kind').hidden = !all.length
  list()
  if (open && !project) shut()
  if (open && !$('item').hidden) {
    const r = row(), now = JSON.stringify([project?.dir, r?.hash, b.begun])
    if (!r) shut()
    else if (now !== seen) load()
    else draw()
  }
}

function list() {
  const all = book.rows ?? []
  const names = JSON.stringify(book.kinds ?? [])
  if (names !== kinds) {
    kinds = names
    const now = $('kind').value
    $('kind').replaceChildren(el('option', { value: '', textContent: '모든 종류' }), el('option', { value: '!', textContent: '손볼 것만' }), ...(book.kinds ?? []).map(([value, textContent]) => el('option', { value, textContent })))
    $('kind').value = now
  }
  const [find, only] = [$('find').value.trim().toLowerCase(), $('kind').value]
  const shown = all.filter(r => r.name.toLowerCase().includes(find) && (!only || (only === '!' ? r.state !== 'good' || r.failed : r.kind === only)))
  const now = JSON.stringify([shown.map(r => [r.name, r.version, words(r)]), open])
  if (now === rows) return
  rows = now
  const at = document.activeElement?.closest('#rows') && document.activeElement.dataset.name
  $('rows').replaceChildren(...shown.map(r => {
    const b = el('button', { className: 'thing', onclick: () => show(r.name) }, el('b', { textContent: r.name }), el('small', {}, two(r)[0], ' · ', two(r)[1], r.version ? ` · ${r.version}판` : ''))
    b.dataset.name = r.name
    b.toggleAttribute('aria-current', r.name === open)
    return el('li', {}, b)
  }), ...(all.length && !shown.length ? [el('li', { className: 'soft', textContent: '맞는 것이 없습니다' })] : []))
  if (at) $('rows').querySelector(`[data-name="${CSS.escape(at)}"]`)?.focus()
}
$('find').oninput = $('kind').onchange = list
$('begin').onclick = () => review('begin').catch(e => put('book-said', String(e), 'bad'))
$('inspect').onclick = () => review('inspect').catch(e => put('book-said', String(e), 'bad'))

// ---- 자세히

export function show(name) {
  // 명세는 제 종이가 따로 있다: 규칙마다 무엇이 달라졌는지를 보인다
  if (name === 'spec') return $('look').click()
  open = name
  $('item-say').value = ''
  $('past').value = ''
  marks.clear()
  cover('item')
  // 내용이 올 때까지는 앞의 것이 보인다. 그것을 보고 누르지 않게 한다. draw 가 다시 켠다
  for (const b of ['item-yes', 'item-change', 'item-no']) $(b).disabled = true
  $('item-body').scrollTop = 0
  load().then(() => $('item-name').focus())
}
function shut() {
  open = null
  if (!$('item').hidden) cover()
  list()
}
$('item-close').onclick = shut

async function load() {
  const name = open, r = row()
  seen = JSON.stringify([$('dir').textContent, r?.hash, book.begun])
  list()
  const fail = e => ({ trouble: String(e) })
  const [m, pic] = await Promise.all([review('artifact', { name }).catch(fail), drawable(name) ? review('picture', { name, commit: null }).then(unpack, fail) : null])
  if (open !== name) return
  more = m
  // 바뀐 그림 위의 상자는 그 그림의 것이 아니다
  if (film.now) marks.clear()
  film.set(pic?.trouble ? null : pic)
  const was = $('past').value, past = m.past ?? []
  $('past').replaceChildren(el('option', { value: '', textContent: past.length ? '고르세요' : '없음' }), ...past.map(p => el('option', { value: p.commit, textContent: `${p.version ? `${p.version}판 · ` : ''}${when(p.at)}${p.approved ? ' · 승인했던 것' : ''} · ${p.said}` })))
  $('past').value = past.some(p => p.commit === was) ? was : ''
  put('past-said', m.no_past ? `옛 버전을 볼 수 없음: ${m.no_past}` : '', 'soft')
  await against()
  draw()
}

/** 맡긴 작업이 만든 것이면 누가 어느 작업으로 만들었는지가 함께 적혀 있다 */
const maker = by => by?.agent ? by.agent + (by.task ? ` (${by.task}번 작업)` : '') : typeof by === 'string' ? by : '적혀 있지 않음'

const pre = textContent => el('pre', { textContent })

function draw() {
  const r = row()
  if (!r) return
  put('item-name', r.name)
  put('item-of', `${kind(r.kind)} · ${r.at}${r.line ? `:${r.line}` : ''}`)
  const [machine, person] = two(r)
  const facts = [
    ['기계의 검수', machine], ['사람의 승인', person, r.approval && ` · 마지막 승인 ${when(r.approval.at)} (${VIA[r.approval.via] ?? r.approval.via}${r.approval.version ? `, ${r.approval.version}판` : ''})`],
    ['버전', r.version ? `${r.version}판` : '아직 대장에 없음'], ['만든 쪽', maker(r.by)],
    ['기대는 것', r.needs.length ? el('span', {}, ...r.needs.flatMap((n, i) => [i ? ', ' : '', el('button', { className: 'link', textContent: n.name, onclick: () => show(n.name) }), n.stale ? el('span', { className: 'wait', textContent: ` (바뀜${n.was ? `: ${n.was}판 → ${n.now ?? '?'}판` : ''})` }) : null])) : '없음'],
    ...(r.why.length ? [['까닭', r.why.join('\n')]] : []),
    ...(more?.art ? [['출처', more.art.source ?? '적혀 있지 않음'], ['이용 허락', more.art.license ?? '적혀 있지 않음']] : []),
  ]
  $('item-facts').replaceChildren(...facts.map(([k, ...v]) => el('div', {}, el('dt', { textContent: k }), el('dd', {}, ...v))))
  $('hear').hidden = !audible(r.name)
  talk(r)
  put('item-why', r.ask ? r.ask.why.join(' · ') : '', 'soft')
  ready()
}

/** 이 결과물에 남긴 말 */
function talk(r) {
  const mine = (book.reviews ?? []).filter(v => v.of === r.name)
  $('item-words').replaceChildren(...(mine.length ? [el('h3', { textContent: `남긴 말 ${mine.length}` }), ...mine.toReversed().map(v => el('p', { textContent: `${v.review}번 ${v.answer === 'reject' ? '거절' : '수정 요청'} · ${when(v.at)}${v.version ? ` · ${v.version}판` : ''}: ${v.notes?.map(n => n.say || '바꾸지 말 것').join(' / ') ?? ''}` }))] : []))
}

function ready() {
  const r = row()
  $('item-yes').disabled = asking || !r?.ask || r.ask.why.length > 0
  $('item-change').disabled = $('item-no').disabled = !r?.ask || !(marks.all.length ? marks.ready : $('item-say').value.trim())
}
$('item-say').oninput = ready
$('item-yes').onclick = async () => {
  asking = true
  ready()
  await asked(row().ask.id, e => put('item-answer', e, 'bad'))
  asking = false
  ready()
}
const refuse = answer => async () => {
  const { id } = row().ask, say = $('item-say').value.trim()
  const done = marks.all.length
    ? review('note', { id, answer, notes: [...marks.send(), ...(say ? [{ box: null, keep: false, say }] : [])], still: false })
    : review('refuse', { id, answer, say })
  await done.then(() => { $('item-say').value = ''; marks.clear() }, e => put('item-answer', String(e), 'bad'))
  ready()
}
$('item-change').onclick = refuse('change')
$('item-no').onclick = refuse('reject')

// ---- 듣기

let playing = 0
$('hear').onclick = async () => {
  if (playing) return quiet()
  const long = await review('hear', { name: open }).catch(e => (put('item-answer', String(e), 'bad'), 0))
  if (!long) return
  playing = setTimeout(quiet, long + 200)
  $('hear').textContent = '그만 듣기'
}
function quiet() {
  clearTimeout(playing)
  playing = 0
  $('hear').textContent = '들어 보기'
  review('hush')
}

// ---- 옛 버전과 견주기

/** 줄마다 같은지 다른지. 두 글이 아주 길면 견주지 않고 나란히만 보인다 */
export function lines(a, b) {
  const [x, y] = [a.split('\n'), b.split('\n')]
  if (x.length * y.length > 4e6) return null
  const long = Array.from({ length: x.length + 1 }, () => new Uint32Array(y.length + 1))
  for (let i = x.length - 1; i >= 0; i--) for (let j = y.length - 1; j >= 0; j--) long[i][j] = x[i] === y[j] ? long[i + 1][j + 1] + 1 : Math.max(long[i + 1][j], long[i][j + 1])
  const out = []
  for (let i = 0, j = 0; i < x.length || j < y.length;) {
    if (i < x.length && j < y.length && x[i] === y[j]) out.push([' ', x[i++], j++])
    else if (j >= y.length || i < x.length && long[i + 1][j] >= long[i][j + 1]) out.push(['-', x[i++]])
    else out.push(['+', y[j++]])
  }
  return out
}

let compared = null
async function against() {
  const name = open, commit = $('past').value
  const old = commit ? await Promise.all([review('before', { name, commit }), film.now ? review('picture', { name, commit }).then(unpack) : null]).catch(e => (put('past-said', String(e), 'bad'), null)) : null
  if (open !== name) return
  compared = old
  film.old = old?.[1] ?? null
  film.draw()
  const now = more?.written ?? '', out = [], small = { ...more?.with }
  if (old) {
    const before = old[0].written, same = before === now && JSON.stringify(old[0].with) === JSON.stringify(small)
    const v = lines(before, now)
    out.push(el('h3', { textContent: same ? '적힌 글은 같음' : '그때와 달라진 곳 (− 그때, + 지금)' }))
    out.push(v ? el('pre', {}, ...v.map(([k, t]) => el('span', { className: k === '-' ? 'gone' : k === '+' ? 'came' : '', textContent: `${k} ${t}\n` }))) : el('div', { className: 'pair' }, pre(before), pre(now)))
    for (const k of new Set([...Object.keys(old[0].with), ...Object.keys(small)])) {
      if (old[0].with[k] !== small[k]) out.push(el('p', { textContent: `${k}` }), pre(`- ${old[0].with[k] ?? '(없었음)'}\n+ ${small[k] ?? '(없어짐)'}`))
    }
  } else if (now) {
    out.push(el('h3', { textContent: '적힌 그대로' }), pre(now), ...Object.entries(small).map(([k, t]) => pre(`${k}\n${t}`)))
  }
  if (more?.trouble) out.push(el('p', { className: 'bad', textContent: more.trouble }))
  $('item-text').replaceChildren(...out)
}
$('past').onchange = () => { if (compared || !$('past').value) against() }
$('against').onclick = () => $('past').value ? against() : put('past-said', '견줄 버전을 먼저 고르세요', 'soft')

// ---- 그림과 애니메이션

const film = {
  now: null, old: null, clip: 0, frame: 0, play: true, due: 0,
  set(v) {
    this.now = v
    $('item-look').hidden = !v
    $('film').hidden = !v?.clips.length
    if (!v) return
    const names = v.clips.map(c => c.name)
    if ([...$('clip').options].map(o => o.textContent).join() !== names.join()) {
      $('clip').replaceChildren(...names.map((n, i) => el('option', { value: i, textContent: n })))
      this.clip = this.frame = 0
    }
    this.frame = Math.min(this.frame, Math.max(0, (v.clips[this.clip]?.frames.length ?? 1) - 1))
  },
  get frames() { return this.now?.clips[this.clip]?.frames ?? [] },
  /** 이음매: 끝의 두 장에서 처음의 두 장으로 */
  order() {
    const n = this.frames.length
    return $('seam').checked && n > 2 ? [...new Set([n - 2, n - 1, 0, 1].filter(k => k >= 0))] : this.frames.map((_, i) => i)
  },
  step(by) {
    const o = this.order(), at = o.indexOf(this.frame)
    this.frame = o[(Math.max(at, 0) + by + o.length) % o.length] ?? 0
    this.draw()
  },
  draw() {
    if (!this.now) return
    const make = (v, title) => {
      const frames = v.clips.length ? v.clips.find(c => c.name === this.now.clips[this.clip]?.name)?.frames : [[0, false, 0]]
      const at = frames?.[Math.min(this.frame, frames.length - 1)]
      if (!at) return el('section', {}, el('h3', { textContent: title }), el('p', { className: 'soft', textContent: '이 클립이 없음' }))
      const paint = (pen, [i, flip], alpha) => {
        pen.save()
        pen.globalAlpha = alpha
        if (flip) pen.setTransform(-1, 0, 0, 1, pen.canvas.width, 0)
        pen.drawImage(v.images[i], 0, 0)
        pen.restore()
      }
      const size = f => Math.max(...v.images.map(i => i[f]))
      const c = el('canvas', { width: size('width'), height: size('height') }), pen = c.getContext('2d')
      if ($('onion').checked && frames.length > 1) for (const d of [-1, 1]) paint(pen, frames[(this.frame + d + frames.length) % frames.length], .3)
      paint(pen, at, 1)
      scale(c, Math.min(12, Math.max(1, 260 / c.width), Math.max(1, 200 / c.height)))
      return el('section', {}, el('h3', { textContent: `${title} ${c.width}x${c.height}` }), el('div', { className: 'glass back' }, c))
    }
    const all = [make(this.now, '지금 것'), ...(this.old ? [make(this.old, '그때 것')] : [])]
    // 끌고 있는 유리를 갈아 치우면 끌기가 끊긴다. 첫 유리는 그대로 두고 그림만 바꾼다
    const kept = $('item-pictures').querySelector('.glass')
    if (kept && all[0].querySelector('canvas')) {
      kept.querySelector('canvas').replaceWith(all[0].querySelector('canvas'))
      kept.parentElement.querySelector('h3').textContent = all[0].querySelector('h3').textContent
      while (kept.parentElement.nextSibling) kept.parentElement.nextSibling.remove()
      $('item-pictures').append(...all.slice(1))
    } else {
      $('item-pictures').replaceChildren(...all)
      drag(all[0].querySelector('.glass'), () => true, box => {
        const c = this.now.clips[this.clip]
        this.stop()
        marks.add({ box, ...(c && { clip: c.name, frame: [this.frame], where: `${c.name} ${this.frame + 1}번째 장`, more: each(this.frame) }) })
      })
    }
    const f = this.frames[this.frame], c = this.now.clips[this.clip]
    put('film-said', f ? `${this.frame + 1} / ${this.frames.length}장 · ${f[2]}틱${c.once ? ' · 한 번만 도는 클립' : ''}` : '', 'soft')
    $('film-play').textContent = this.play ? '멈춤' : '재생'
    over()
  },
  stop() {
    this.play = false
    this.draw()
  },
}

/** 이 장에만인가, 클립의 모든 장에인가 */
const each = k => changed => {
  const mark = marks.all[marks.drawing], c = el('input', { type: 'checkbox', checked: !mark.frame.length, onchange: () => { mark.frame = c.checked ? [] : [k]; changed() } })
  return el('label', {}, c, ' 이 클립의 모든 장')
}

const marks = new Marks('item-marks', all => {
  if (all) over()
  ready()
})

function over() {
  const glass = $('item-pictures').querySelector('.glass')
  if (!glass) return
  const c = film.now?.clips[film.clip]
  const here = m => c ? m.clip === c.name && (!m.frame?.length || m.frame.includes(film.frame)) : m.clip == null
  const olds = (book.reviews ?? []).filter(v => v.of === open && !v.moment && !v.candidate).flatMap(v => v.notes.filter(n => n.box && n.state !== 'closed' && here(n)).map(n => ({ area: n.box, name: `${v.review}.${n.n}`, keep: n.keep, old: true })))
  boxes(glass, [...olds, ...marks.all.map((m, i) => [m, i]).filter(([m]) => here(m)).map(([m, i]) => ({ area: m.box, name: i + 1, keep: m.keep }))])
}

$('clip').onchange = () => { [film.clip, film.frame] = [+$('clip').value, 0]; film.draw() }
$('film-play').onclick = () => { film.play = !film.play; film.due = performance.now(); film.draw() }
$('film-back').onclick = () => { film.play = false; film.step(-1) }
$('film-on').onclick = () => { film.play = false; film.step(1) }
$('onion').onchange = $('seam').onchange = () => film.draw()

function turn(now) {
  const f = film.frames[film.frame]
  if (f && film.play && !$('item').hidden && film.order().length > 1) {
    if (now - film.due > 2000) film.due = now
    const long = f[2] * 1000 / (film.now.fps ?? 60) / +$('speed').value
    if (now - film.due >= long) {
      film.due += long
      film.step(1)
    }
  }
  requestAnimationFrame(turn)
}
requestAnimationFrame(turn)
