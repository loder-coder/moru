// 명세에 대한 사람의 답: 상태 영역의 승인 줄, 승인하기 전에 보는 화면, 거절과 수정 요청.
//
// 여기서는 아무것도 승인하지 못한다. [승인 창 열기]는 Windows 의 확인 창을 띄워 달라고 청할 뿐이고, 무엇을 승인하는지는
// Rust 가 정한다. 넘기는 것은 "내가 보이고 있던 것은 이것이다"라는 표시(id)뿐이다.

import { $, asked, cover, el, put, review, VIA, when } from './page.js'

// 색만으로 알리지 않는다. 늘 말이 먼저다
const IS = { approved: ['승인됨', 'good'], needed: ['승인 필요', 'wait'], changed: ['변경됨', 'wait'], failed: ['검수 실패', 'bad'], checking: ['검수 중', ''] }
const ORDER = ['의도', '규칙', '상수', '이름의 뜻', '목표', '시나리오', '증명 없이 믿는 것']

let now = null, asking = false

export function answers({ project, approval }) {
  now = project ? approval : null
  const [word, kind] = IS[now?.is] ?? ['', '']
  put('verdict', word, kind)
  put('lately', now ? lately(now) : '')
  $('look').hidden = !now?.changes
  put('ask-of', project ? `${project.name} · ${project.dir}` : '')
  if (!$('ask').hidden) draw()
}

function lately({ last, is, files, trouble }) {
  if (trouble) return `· 승인 이력을 읽을 수 없음: ${trouble}`
  if (last) return `· 마지막 승인 ${when(last.at)} (${VIA[last.via] ?? last.via})${files?.length ? ` · 그 뒤로 바뀐 파일 ${files.length}개` : ''}`
  return is === 'approved' || is === 'changed' ? '· 언제 승인했는지는 기록에 없음' : ''
}

const list = v => el('ul', {}, ...v.map(x => el('li', { textContent: `· ${x}` })))

function draw() {
  const a = now ?? {}, c = a.changes
  const body = $('ask-body')
  if (c) {
    const top = body.scrollTop
    const groups = ORDER.map(k => [k, c.filter(x => x.kind === k)]).filter(g => g[1].length)
    const change = x => el('div', { className: 'change' },
      el('p', {}, el('b', { textContent: x.how }), ` ${x.name}`),
      x.old != null && x.new != null ? el('pre', { textContent: `전: ${x.old}\n후: ${x.new}` }) : el('pre', { textContent: x.old ?? x.new }))
    body.replaceChildren(
      el('h3', { textContent: c.length ? a.first ? `처음 하는 승인: 명세 전체 ${c.length}가지` : `승인한 명세에서 달라진 곳 ${c.length}가지` : a.first ? '처음 하는 승인: 명세가 비어 있음' : '승인한 명세와 같음' }),
      ...groups.flatMap(([k, v]) => [el('h3', { textContent: `${k} ${v.length}` }), ...v.map(change)]),
      ...(a.files?.length ? [el('h3', { textContent: `마지막 승인 뒤로 바뀐 파일 ${a.files.length}` }), list(a.files.map(f => `${f.how} ${f.name}`))] : []),
      el('h3', { textContent: '기계의 검수' }), el('p', { textContent: `${a.checked} (빠른 검수). 통과는 승인이 아닙니다.` }),
      el('h3', { textContent: '기계가 검수하지 않은 것' }), list(a.unchecked),
      el('h3', { textContent: '승인하면' }), list(a.after),
    )
    body.scrollTop = top
  } else body.replaceChildren(el('p', { className: 'soft', textContent: a.why?.join('\n') ?? '' }))
  put('ask-why', a.can ? '' : a.why?.join(' · ') ?? '', 'soft')
  ready()
}

function ready() {
  $('ask-yes').disabled = asking || !now?.can
  $('ask-no').disabled = $('ask-change').disabled = !now?.id || !$('ask-say').value.trim()
}


$('look').onclick = () => {
  cover('ask')
  draw()
  $('ask-body').scrollTop = 0
  $('ask-title').focus()
}
$('ask-close').onclick = () => {
  cover()
  $('look').focus()
}
$('ask-say').oninput = ready
$('ask-yes').onclick = async () => {
  asking = true
  ready()
  // 됐는지는 돌아온 값이 아니라 상태로 안다. 여기서는 청하지 못한 까닭만 받는다
  await asked(now.id, e => put('ask-answer', e, 'bad'))
  asking = false
  ready()
}
const refuse = answer => async () => {
  await review('refuse', { id: now.id, answer, say: $('ask-say').value })
    .then(() => { $('ask-say').value = '' }, e => put('ask-answer', String(e), 'bad'))
  ready()
}
$('ask-no').onclick = refuse('reject')
$('ask-change').onclick = refuse('change')
