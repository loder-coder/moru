# GScript 명세

**이 프로젝트에서 GScript는 `.moru` 언어를 가리킨다.** 지시서가 GScript라고 부른 언어는 저장소에 없었고, 사용자가 새로 만들지 않고 `.moru`를 발전시키기로 정했다 ([ADR 0001](ADR/0001-keep-moru-language.md)).

- 문법 전체: [LANGUAGE.md](LANGUAGE.md)
- 검증 방식과 믿어야 하는 것: [DESIGN.md](DESIGN.md)
- 더할 문법의 제안: [ENGINE_SPECIFICATION.md](ENGINE_SPECIFICATION.md)

## 언어를 바꿀 때의 규칙

1. AI가 한 번에 읽는 분량을 지킨다. `LANGUAGE.md`는 기능을 더해도 지금의 1.5배를 넘기지 않는다.
2. 새 문법은 그것 없이 만든 견본이 실제로 불편했을 때만 더한다.
3. 증명에 닿는 문법은 무작위 대조 시험(`Gen`)과 심은 결함(`tools/plant.py`)을 함께 더한다.
4. 그리기 문법은 상태를 바꾸지 못한다.
5. 바꾼 뒤에는 이 언어를 처음 보는 AI에게 문서만 주고 작은 게임을 만들게 한다. 지난번 시험은 우리가 떠올리지 못한 문제를 가장 많이 찾았다.
