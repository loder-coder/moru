// 후보 견주기. 그림은 같은 배율과 같은 바탕으로, 게임 화면은 같은 입력을 준 같은 틱으로 나란히 놓는다.
// 고르는 것은 Windows 의 확인 창에서만 된다. 여기의 단추는 그 창을 청할 뿐이다.

import { $, asked, cover, el, put, review, when } from './page.js'
import { scale, unpack } from './pictures.js'

let sets = [], reviews = [], still = false, open = null, drawn = ''

export function pairs({ project, book, run }) {
  sets = book.sets ?? []
  reviews = book.reviews ?? []
  still = run.is === 'still'
  $('tab-sets').textContent = sets.length ? `후보 ${sets.length}` : '후보'
  const now = JSON.stringify([project?.dir, sets])
  if (now !== drawn) {
    drawn = now
    $('sets').replaceChildren(...(sets.length ? sets.map(item) : [el('p', { className: 'soft', textContent: project ? 'AI 가 만든 후보가 여기에 모입니다. 고르기 전에는 게임에 섞이지 않습니다.' : '' })]))
    if (open && !$('pair').hidden) sets.some(s => s.name === open) ? show(open) : cover()
  }
}

const item = s => el('button', { className: 'thing', onclick: () => show(s.name) },
  el('b', { textContent: s.name }), el('small', { textContent: s.trouble ?? `${s.of} · ${s.choices.map(c => c.letter).join(' ')}${s.picked ? ` · ${s.picked.choice} 을(를) 고름` : ''}` }))

/** 무엇이 달라졌는가를 한 줄로 (game_compare 의 답) */
function apart(a) {
  if (!a) return ''
  const out = [a.state_first_differs === null ? '게임의 상태는 같음' : `상태가 ${a.state_first_differs}틱부터 다름`]
  out.push(a.screen_first_differs === null ? '화면도 같음' : `화면이 ${a.screen_first_differs}틱부터 다름`)
  const ends = Object.entries(a.at_the_end ?? {}).slice(0, 6).map(([k, [x, y]]) => `${k} ${JSON.stringify(x)} → ${JSON.stringify(y)}`)
  if (ends.length) out.push(`끝에서: ${ends.join(', ')}`)
  return out.join(' · ')
}

async function show(name) {
  const s = sets.find(s => s.name === name)
  open = name
  cover('pair')
  put('pair-name', `후보 ${name}`)
  put('pair-of', s.trouble ?? `${s.of} · ${when(s.at)}`)
  if (s.trouble) return $('pair-body').replaceChildren()
  const list = $('moment'), was = list.value
  const all = [['first', '켠 직후'], ...(still ? [['still', '지금 멈춰 둔 순간']] : []), ...reviews.filter(r => r.moment).map(r => [String(r.review), `${r.review}번 답의 순간 (${r.moment.tick}틱)`])]
  list.replaceChildren(...all.map(([value, textContent]) => el('option', { value, textContent })))
  list.value = all.some(a => a[0] === was) ? was : still ? 'still' : 'first'
  const bytes = await review('compare', { set: name, at: list.value }).catch(e => String(e))
  if (open !== name) return
  if (typeof bytes === 'string') return $('pair-body').replaceChildren(el('p', { className: 'bad', textContent: bytes }))
  const v = unpack(bytes)
  const room = Math.max(120, ($('pair-body').clientWidth - 40) / v.shown.length - 16)
  const big = f => Math.max(1, ...v.shown.map(x => x[f] === null ? 0 : v.images[x[f]].width))
  const image = (i, k) => {
    if (i === null) return null
    const by = scale(v.images[i], k)
    return el('div', {}, el('div', { className: 'back' }, v.images[i]), by < 1 ? el('small', { textContent: `${Math.round(by * 100)}% 로 줄여 보임` }) : null)
  }
  const [small, large] = [Math.min(8, room / big('picture')), room / big('screen')]
  $('pair-body').replaceChildren(el('p', { className: 'soft', textContent: `게임 화면은 모두 같은 씨앗과 같은 입력으로 ${v.tick}틱까지 간 것입니다.` }), el('div', { className: 'pair' }, ...v.shown.map(x => {
    const c = s.choices.find(c => c.letter === x.name)
    const pick = c && el('button', { textContent: `${c.letter} 고르기…`, className: 'main', disabled: !c.id || c.why.length > 0, onclick: () => asked(c.id, e => put('pair-answer', e, 'bad')) })
    const mark = c && el('label', {}, el('input', { type: 'radio', name: 'mark', value: c.letter, onchange: ready }), ` ${c.letter} 에 수정 요청`)
    return el('section', { ariaLabel: c ? `후보 ${x.name}` : '지금 것' }, el('h3', { textContent: c ? `후보 ${x.name}` : '지금 것' }),
      image(x.picture, small), x.trouble ? el('p', { className: 'bad', textContent: x.trouble }) : image(x.screen, large),
      c?.say ? el('p', { textContent: c.say }) : null, el('p', { className: 'soft', textContent: apart(x.apart) }), c?.why.length ? el('p', { className: 'soft', textContent: c.why.join(' · ') }) : null, c ? el('div', { className: 'row' }, pick, mark) : null)
  })))
  ready()
  $('pair-name').focus()
}

const marked = () => $('pair-body').querySelector('input[name=mark]:checked')?.value
function ready() {
  const said = $('pair-say').value.trim(), s = sets.find(s => s.name === open)
  $('pair-no').disabled = !said || !s?.id
  $('pair-change').disabled = !said || !marked() || !s?.id
}
const send = (id, answer) => review('refuse', { id, answer, say: $('pair-say').value }).then(() => { $('pair-say').value = ''; ready() }, e => put('pair-answer', String(e), 'bad'))
$('pair-say').oninput = ready
$('pair-no').onclick = () => send(sets.find(s => s.name === open).id, 'reject')
$('pair-change').onclick = () => send(sets.find(s => s.name === open).choices.find(c => c.letter === marked()).id, 'change')
$('moment').onchange = () => show(open)
$('bright').onchange = () => $('pair-body').classList.toggle('bright', $('bright').checked)
$('pair-close').onclick = () => { open = null; cover() }
