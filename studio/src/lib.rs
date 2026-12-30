//! Studio 의 알맹이. 창과 웹 화면을 모른다. 그래서 창 없이 시험할 수 있다.
//!
//! folder   연 프로젝트 하나: 울타리 안의 파일과 기계의 검수
//! player   게임 하나를 제 박자로 돌리는 줄기: 입력을 받고 화면과 소리를 낸다
//! preview  화면 한 장을 웹 화면으로 건네는 자리
//! answers  사람의 답이 지나는 길: 승인을 청하는 것과, 거절하는 것
//! confirm  승인을 묻는 Windows 의 창
//! consent  승인할 것을 사람에게 보이는 말로: 승인 영역과 확인 창의 글과 그림
//! book     결과물 대장, 사람의 답, 후보를 화면에 보일 꼴로
//! looking  멈추고 살펴보기: 게임의 한 순간, 상자, 주석
//! hearing  소리 하나를 들려주기
//! crew     AI 에게 맡기는 작업: 목록, 맡기기 전에 보일 글, 하는 동안의 소식
//! desk     모두를 묶는다: 열기, 실행, 중지, 승인, 그리고 지금의 상태
//!
//! 창과 단추를 잇는 것은 main.rs 이고, 엔진은 moru 라이브러리다. 엔진은 Studio 를 모른다.

pub mod answers;
pub mod book;
pub mod confirm;
pub mod consent;
pub mod crew;
pub mod desk;
pub mod folder;
pub mod hearing;
pub mod looking;
pub mod player;
pub mod preview;
