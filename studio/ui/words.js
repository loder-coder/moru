// 남긴 말: 거절, 수정 요청, 주석과 AI 의 답. 닫는 것은 사람만 하고, Windows 의 확인 창에서 한다.

import { $, asked, el, put, when } from './page.js'
import { show } from './things.js'
import { visit } from './still.js'

const ANSWER = { reject: '거절', change: '수정 요청', approve: '승인' }
const STATE = { open: ['열림', 'wait'], answered: ['답함, 확인 필요', 'wait'], closed: ['닫음', 'good'] }
let seen = ''

export function said({ project, book }) {
  const all = book.reviews ?? [], left = all.flatMap(r => r.notes ?? []).filter(n => n.state !== 'closed').length
  $('tab-words').textContent = left ? `남긴 말 ${left}` : '남긴 말'
  const now = JSON.stringify([project?.dir, all])
  if (now === seen) return
  seen = now
  const names = new Set((book.rows ?? []).map(r => r.name))
  $('words').replaceChildren(...(all.length ? all.toReversed().map(r => one(r, names)) : [el('p', { className: 'soft', textContent: project ? '거절하거나 고쳐 달라고 한 말이 여기에 모이고, 다음 작업에 전해집니다.' : '' })]))
}

function one(r, names) {
  if (r.trouble) return el('section', { className: 'word' }, el('h3', { textContent: `${r.review}번` }), el('p', { className: 'bad', textContent: r.trouble }))
  const tell = e => put('side-answer', String(e), 'bad')
  return el('section', { className: 'word' },
    el('h3', {}, `${r.review}번 ${ANSWER[r.answer]} · `, names.has(r.of) && r.of !== 'spec' ? el('button', { className: 'link', textContent: r.of, onclick: () => show(r.of) }) : r.of),
    el('small', { textContent: `${when(r.at)}${r.version ? ` · ${r.version}판` : ''}${r.candidate ? ` · 후보 ${r.candidate}` : ''}` }),
    ...r.notes.map(n => {
      const [word, kind] = STATE[n.state]
      const from = n.drawn_by?.[0]
      return el('div', { className: 'note' },
        el('p', {}, el('b', { className: kind, textContent: `${n.n}. ${word}` }), n.keep ? ' · 바꾸지 말 것' : ''),
        n.say ? el('p', { textContent: n.say }) : null,
        n.lost ? el('p', { className: 'bad', textContent: `지킬 곳이 달라짐: ${n.lost}` }) : null,
        from ? el('small', { textContent: `${from.source ?? from.draw} — ${from.at}` }) : null,
        n.reply ? el('p', { textContent: `AI: ${n.reply}` }) : null,
        n.close ? el('button', { textContent: '확인하고 닫기…', onclick: () => asked(n.close, tell) }) : null)
    }),
    r.moment ? el('button', { textContent: '지금 코드로 그 순간 보기', onclick: () => visit(r.review).catch(tell) }) : null)
}
