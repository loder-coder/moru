// 도트 그림을 보이고, 그 위에 상자를 친다. 좌표는 늘 그림의 도트다: 크게 보든 작게 보든 같은 곳을 가리킨다.

import { $, el } from './page.js'

/** Rust 가 준 한 덩이(view::View::packet)를 푼다. images 는 도트 크기 그대로의 canvas 가 된다 */
export function unpack(bytes) {
  const n = new DataView(bytes).getUint32(0, true)
  const head = JSON.parse(new TextDecoder().decode(new Uint8Array(bytes, 4, n)))
  let at = 4 + n
  head.images = head.images.map(([width, height]) => {
    const c = el('canvas', { width, height }), size = width * height * 4
    c.getContext('2d').putImageData(new ImageData(new Uint8ClampedArray(bytes, at, size), width, height), 0, 0)
    at += size
    return c
  })
  return head
}

/** 모니터의 점에 딱 맞는, k 배를 넘지 않는 정수 배로 키운다. 자리가 모자라면 그만큼 줄이고, 그 배율을 돌려준다 */
export function scale(canvas, k) {
  const most = k * devicePixelRatio, by = (most >= 1 ? Math.floor(most) : most) / devicePixelRatio
  canvas.classList.toggle('small', most < 1)
  canvas.style.width = `${canvas.width * by}px`
  canvas.style.height = `${canvas.height * by}px`
  return by
}

/** 유리(glass) 하나: 그림과 그 위의 상자들. 같은 유리의 canvas 는 크기가 바뀔 수 있으므로 자리는 백분율로 놓는다 */
export function boxes(glass, list) {
  glass.querySelectorAll('.box').forEach(b => b.remove())
  const c = glass.querySelector('canvas')
  for (const { area: [x, y, w, h], name, keep, old } of list) {
    const b = el('span', { className: `box${keep ? ' keep' : ''}${old ? ' old' : ''}` }, el('i', { textContent: `${name}${keep ? ' 지킴' : ''}` }))
    Object.assign(b.style, { left: `${x / c.width * 100}%`, top: `${y / c.height * 100}%`, width: `${w / c.width * 100}%`, height: `${h / c.height * 100}%` })
    glass.append(b)
  }
}

/** 끌어서 상자를 친다. 놓으면 done([x, y, 폭, 높이]) */
export function drag(glass, can, done) {
  let from = null, ghost = null
  const at = e => {
    const c = glass.querySelector('canvas'), r = c.getBoundingClientRect()
    const one = (v, a, size, n) => Math.min(Math.max(Math.floor((v - a) * n / size), 0), n - 1)
    return [one(e.clientX, r.left, r.width, c.width), one(e.clientY, r.top, r.height, c.height)]
  }
  const area = e => {
    const to = at(e), [x, y] = [0, 1].map(i => Math.min(from[i], to[i]))
    return [x, y, Math.abs(to[0] - from[0]) + 1, Math.abs(to[1] - from[1]) + 1]
  }
  glass.addEventListener('pointerdown', e => {
    if (e.button !== 0 || !can()) return
    e.preventDefault()
    from = at(e)
    glass.setPointerCapture(e.pointerId)
    ghost = el('span', { className: 'box ghost' })
    glass.append(ghost)
  })
  glass.addEventListener('pointermove', e => {
    if (!from) return
    const c = glass.querySelector('canvas'), [x, y, w, h] = area(e)
    Object.assign(ghost.style, { left: `${x / c.width * 100}%`, top: `${y / c.height * 100}%`, width: `${w / c.width * 100}%`, height: `${h / c.height * 100}%` })
  })
  const end = e => {
    if (!from) return
    const a = area(e)
    from = null
    ghost.remove()
    if (e.type === 'pointerup') done(a)
  }
  glass.addEventListener('pointerup', end)
  glass.addEventListener('pointercancel', end)
}

/** 아직 보내지 않은 주석들. 화면에 단 것과 그림에 단 것이 같은 꼴을 쓴다 */
export class Marks {
  constructor(list, changed) {
    Object.assign(this, { list: $(list), changed, all: [] })
  }
  add(mark) {
    this.all.push({ say: '', keep: false, ...mark })
    this.draw()
    this.list.lastElementChild.querySelector('input[type=text]').focus()
  }
  clear() {
    if (!this.all.length) return
    this.all = []
    this.draw()
  }
  draw() {
    this.list.replaceChildren(...this.all.map((m, i) => {
      const [x, y, w, h] = m.box
      this.drawing = i
      const say = el('input', { type: 'text', value: m.say, placeholder: '무엇을 어떻게', ariaLabel: `${i + 1}번에 할 말`, oninput: () => { m.say = say.value; this.changed(false) } })
      const keep = el('input', { type: 'checkbox', checked: m.keep, onchange: () => { m.keep = keep.checked; this.changed(true) } })
      const drop = el('button', { textContent: '지우기', onclick: () => { this.all.splice(i, 1); this.draw() } })
      const row = el('div', { className: 'row' }, el('b', { textContent: i + 1 }), say, el('label', {}, keep, ' 바꾸지 마세요'), m.more?.(() => this.changed(true)) ?? null, drop)
      return el('li', {}, row, el('p', { className: 'soft', textContent: `상자 ${x}, ${y} · ${w}x${h}${m.where ? ` · ${m.where}` : ''}` }), ...(m.drawn ?? []))
    }))
    this.changed(true)
  }
  /** Rust 로 보낼 것 */
  send() {
    return this.all.map(m => ({ box: m.box, keep: m.keep, say: m.say, ...(m.clip != null && { clip: m.clip, frame: m.frame }) }))
  }
  get ready() {
    return this.all.length > 0 && this.all.every(m => m.keep || m.say.trim())
  }
}
