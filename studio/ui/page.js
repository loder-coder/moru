// 화면의 여러 곳에서 쓰는 것

export const { invoke } = window.__TAURI__.core
export const $ = id => document.getElementById(id)

export function put(id, text, kind = '') {
  // 같은 말을 다시 넣으면 화면 낭독기가 되풀이해 읽는다
  if ($(id).textContent !== text) $(id).textContent = text
  $(id).className = kind
}

/** 요소 하나. 글은 늘 글자로만 들어간다: 프로젝트의 글은 남이 쓴 것일 수 있다 */
export function el(tag, more = {}, ...inside) {
  const e = Object.assign(document.createElement(tag), more)
  e.append(...inside.filter(x => x != null))
  return e
}

/** 2026-12-29T14:08:25Z 를 이 컴퓨터의 시각으로 */
export const when = at => new Date(at).toLocaleString('ko-KR', { year: 'numeric', month: 'numeric', day: 'numeric', hour: '2-digit', minute: '2-digit' })
export const VIA = { terminal: '터미널', studio: 'Studio' }

/** 가운데를 덮는 종이는 한 번에 하나다. 이름이 없으면 모두 걷는다 */
export function cover(id) {
  for (const a of document.querySelectorAll('.cover')) a.hidden = a.id !== id
  // 지난 답은 새로 연 종이의 것이 아니다
  old = last
  told(null)
}

// 승인이나 거절의 끝에 할 말. 열린 종이에, 없으면 왼쪽의 탭에 보인다
let last = 'null', old = ''
export function answered(answer) {
  last = JSON.stringify(answer ?? null)
  if (last !== old) old = ''
  told(old ? null : answer)
}
function told(answer) {
  const at = answer?.work ? 'talk' : [...document.querySelectorAll('.cover')].find(a => !a.hidden)?.id
  for (const id of ['ask', 'item', 'pair', 'side', ...(answer?.work ? ['talk'] : [])]) put(`${id}-answer`, (at ?? 'side') === id ? answer?.said ?? '' : '', answer && (answer.good ? 'good' : 'bad'))
}

/** 답할 때의 이름표와 실패한 까닭. 됐는지는 돌아온 값이 아니라 상태로 안다 */
export const asked = (id, tell) => invoke('plugin:approval|ask', { id }).catch(e => tell(String(e)))
export const review = (name, args) => invoke(`plugin:review|${name}`, args)

/** 기계의 검수와 사람의 승인을 저마다 말로. 색은 거들 뿐이다 */
export function words(r) {
  const machine = r.failed ? ['검수 실패', 'bad'] : r.state === 'changed' ? ['바뀜, 확인 전', 'wait'] : r.state === 'stale' ? ['낡음', 'wait'] : r.checked ? ['검수 통과', 'good'] : ['확인 전', 'wait']
  const person = r.approved === null ? ['승인 필요 없음', ''] : r.approved ? ['승인됨', 'good'] : r.refused ? ['거절함', 'bad'] : ['승인 필요', 'wait']
  return [machine, person]
}
