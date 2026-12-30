// AI 에게 맡기는 작업. 대화 자리에 작업을 적고, 하는 동안의 소식과 끝난 모습을 보인다.
// 적는 것은 맡기는 것이 아니다. 맡기기 단추는 Windows 의 확인 창을 띄울 뿐이다.

import { $, asked, el, invoke, put } from './page.js'
import { show } from './things.js'

const work = (name, args) => invoke(`plugin:work|${name}`, args)
const KIND = { done: 'good', approval_required: 'wait', retry: 'wait', blocked: 'bad', running: 'live', checking: 'live' }
/** 화면에 둘 작업의 수. 나머지는 `moru tasks` 로 본다 */
const MOST = 30

let state = {}, seen = '', live = null
// 기록을 펼쳐 둔 시도와, 지금 답하는 작업
const open = new Map()
let answering = null

export function crew(s) {
  if (s.project?.dir !== state.project?.dir) {
    open.clear()
    to(null)
    $('said').replaceChildren()
    seen = ''
  }
  // 끝났으면 "맡겼습니다" 는 지난 말이다
  if (state.answer?.work && !s.answer) put('talk-answer', '')
  state = s
  live = s.live
  const { agents = [], tasks = [] } = s.crew
  hands(agents)
  how()
  const now = JSON.stringify([s.project?.dir, s.crew, live?.task])
  if (now !== seen && s.project) list(tasks)
  seen = now
  news(live)
}

/** 하는 일의 소식만 바뀌었다 */
export function news(v) {
  const other = live?.task !== v?.task
  live = v
  if (other && state.project) list(state.crew.tasks ?? [])
  const { tasks = [], agents = [], runtime, trouble } = state.crew ?? {}
  $('crew-stop').hidden = !live
  if (live) {
    const turn = live.turn ? ` · ${live.turn}번째 시도 (${live.tries}번까지)` : ''
    put('crew', `${live.task}번 ${live.word} · ${live.agent}${turn} · ${clock(live.seconds)}`, 'live')
    return void fill()
  }
  const n = is => tasks.filter(t => t.is === is).length
  const parts = [['approval_required', '승인 필요'], ['blocked', '막힘'], ['retry', '다시 해야 함'], ['ready', '준비됨'], ['waiting', '기다림']].filter(p => n(p[0])).map(p => `${p[1]} ${n(p[0])}`)
  const who = !agents.length ? '' : !runtime ? 'Claude Code 를 찾는 중' : runtime.trouble ? '실행기를 쓸 수 없음' : `${runtime.name} ${runtime.version}`
  put('crew', !state.project ? '—' : trouble ? trouble : !agents.length ? '맡을 에이전트의 정의가 없음 (.moru/agents/)' : [who, ...(parts.length ? parts : ['맡긴 것 없음'])].join(' · '), trouble || runtime?.trouble ? 'bad' : '')
}
const clock = s => `${Math.floor((s ?? 0) / 60)}:${String((s ?? 0) % 60).padStart(2, '0')}`

// ---- 작업의 목록

function list(tasks) {
  const box = $('said'), low = box.scrollHeight - box.scrollTop - box.clientHeight < 30
  const more = tasks.length - MOST
  box.replaceChildren(...(more > 0 ? [el('li', { className: 'soft', textContent: `앞의 작업 ${more}개는 moru tasks 로 봅니다` })] : []), ...tasks.slice(-MOST).map(one))
  if (low) box.scrollTop = box.scrollHeight
}

function one(t) {
  const tell = e => put('talk-answer', String(e), 'bad')
  const mine = live?.task === t.task
  const b = (textContent, onclick, more = {}) => el('button', { textContent, onclick, ...more })
  const why = t.ask?.why[0]
  const row = mine ? [] : [
    t.ask && b(t.tries ? '다시 맡기기…' : '맡기기…', () => asked(t.ask.id, tell), { disabled: !!why || !!live, className: 'main' }),
    t.ask && why?.includes('Claude') && b('다시 찾기', () => work('look')),
    (t.asked || t.is === 'retry' || t.is === 'blocked') && t.tries && b(t.asked ? '답하기' : '덧붙여 말하기', () => to(t.task)),
    t.run && b(open.has(t.run) ? '기록 접기' : '기록 보기', () => log(t.run).catch(tell)),
  ].filter(Boolean)
  return el('li', { className: 'task', id: `task-${t.task}` },
    el('p', {}, el('b', { className: KIND[t.is] ?? 'soft', textContent: `${t.task}번 ${mine ? live.word : t.word}` }), ` ${t.agent ?? '?'} — ${t.goal ?? ''}`),
    ...(mine ? [el('div', { className: 'live-news' })] : [
      ...t.why.map(w => el('p', { className: 'soft', textContent: w })),
      ...(t.said ?? []).map(w => el('p', { className: 'soft', textContent: `덧붙인 말: ${w}` })),
      ...(t.guesses ?? []).map(w => el('p', { className: 'wait', textContent: `AI의 짐작: ${w}` })),
      t.files?.length ? el('p', { className: 'soft', textContent: `바뀐 파일: ${t.files.join(', ')}` }) : null,
      t.made?.length ? el('p', { className: 'soft' }, '만든 것: ', ...t.made.map(m => el('button', { className: 'link', textContent: `${m.name} ${m.version}판`, onclick: () => show(m.name) }))) : null,
      why && row.length ? el('p', { className: 'bad', textContent: why }) : null,
    ]),
    row.length ? el('div', { className: 'row' }, ...row) : null,
    open.has(t.run) && !mine ? record(open.get(t.run)) : null)
}

/** 하는 동안: 마지막 말, 쓴 도구, 바뀐 파일, 확인한 것 */
function fill() {
  const box = document.querySelector(`#task-${live.task} .live-news`)
  if (!box) return
  document.querySelector(`#task-${live.task} b`).textContent = `${live.task}번 ${live.word}`
  const used = new Map()
  for (const t of live.tools ?? []) used.set(t, (used.get(t) ?? 0) + 1)
  const lines = [
    live.text && ['', live.text.length > 400 ? `…${live.text.slice(-400)}` : live.text],
    used.size && ['soft', `쓴 도구: ${[...used].map(([t, n]) => n > 1 ? `${t} ×${n}` : t).join(', ')}`],
    live.files?.length && ['soft', `바뀐 파일: ${live.files.join(', ')}`],
    ...(live.checks ?? []).filter(c => c.ok !== undefined).map(c => [c.ok ? 'good' : 'bad', `${c.ok ? '통과' : '실패'} ${c.what}`]),
  ].filter(Boolean)
  const now = JSON.stringify(lines)
  if (box.dataset.now === now) return
  box.dataset.now = now
  const low = $('said').scrollHeight - $('said').scrollTop - $('said').clientHeight < 60
  box.replaceChildren(...lines.map(([className, textContent]) => el('p', { className, textContent })))
  if (low) box.parentElement.scrollIntoView({ block: 'nearest' })
}

async function log(run) {
  if (!open.delete(run)) open.set(run, await work('log', { run }))
  list(state.crew.tasks)
}
const OK = { true: ['통과', 'good'], false: ['실패', 'bad'] }
const PROOF = { proved: '증명', ran: '돌려 봄', seen: '봄', judged: 'AI의 말', approved: '사람의 승인' }
function record({ lines, checks }) {
  return el('div', { className: 'record' },
    el('p', { className: 'soft', textContent: '조율자가 확인한 것과 AI의 말' }),
    el('ul', {}, ...checks.map(c => el('li', {}, el('b', { className: OK[c.ok]?.[1] ?? 'soft', textContent: OK[c.ok]?.[0] ?? PROOF[c.kind] }), ` ${c.what}${c.detail ? ` — ${c.detail}` : ''}`))),
    el('p', { className: 'soft', textContent: 'AI가 한 일' }),
    el('pre', { textContent: lines.join('\n') }))
}

// ---- 적기

function hands(agents) {
  const good = agents.filter(a => !a.trouble), pick = $('hand-agent')
  const names = good.map(a => a.id).join()
  if (pick.dataset.names !== names) {
    pick.dataset.names = names
    pick.replaceChildren(...good.map(a => el('option', { value: a.id, textContent: a.id })))
  }
  $('hand').hidden = !good.length || answering !== null
  role()
}
function role() {
  const a = (state.crew?.agents ?? []).find(a => a.id === $('hand-agent').value)
  put('hand-role', a ? `${a.role} · 쓰는 곳 ${a.writes}` : '', 'soft')
}
$('hand-agent').onchange = role

/** 지금 적는 말은 이 작업에 하는 것이다. 없으면 새 작업이다 */
function to(task) {
  answering = task
  $('reply').hidden = task === null
  put('reply-to', task === null ? '' : `${task}번 작업에 말하는 중`)
  $('hand').hidden = task !== null || !$('hand-agent').options.length
  how()
  if (task !== null) $('say').focus()
}
$('reply-no').onclick = () => to(null)

function how() {
  const say = $('say'), has = $('hand-agent').options.length > 0
  const what = answering !== null ? '다음 시도에 전할 말을 적으세요.' : has ? '맡길 일을 적으세요.' : '만들고 싶은 게임을 설명하세요.'
  if (say.placeholder !== what) {
    say.placeholder = what
    say.setAttribute('aria-label', what)
  }
  put('talk-how', answering !== null ? 'Enter 로 적습니다. 적은 말은 다시 맡길 때 전해집니다.'
    : has ? 'Enter 로 작업을 적고 Shift+Enter 로 줄을 바꿉니다. 적은 것만으로는 시작하지 않습니다. 맡기기를 누르고 확인 창에서 정합니다.'
    : 'Enter 로 적고 Shift+Enter 로 줄을 바꿉니다. 맡을 에이전트의 정의(.moru/agents/)가 있는 프로젝트를 열어야 작업이 됩니다. 지금 적은 말은 이 창에만 있습니다.')
}

/** 적은 말 하나. 적히지 않았으면 던진다 */
export async function speak(text) {
  put('talk-answer', '')
  if (answering !== null) {
    await work('tell', { task: answering, say: text })
    to(null)
  } else if (state.project && $('hand-agent').value) {
    const k = await work('create', { agent: $('hand-agent').value, goal: text, writes: $('hand-writes').value })
    $('hand-writes').value = ''
    put('talk-answer', `${k}번 작업을 적었습니다`, 'good')
  } else {
    const li = el('li', { textContent: text })
    $('said').append(li)
    li.scrollIntoView()
  }
}

$('crew-stop').onclick = () => {
  $('crew-stop').disabled = true
  work('cancel').finally(() => setTimeout(() => ($('crew-stop').disabled = false), 1000))
}
