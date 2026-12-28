//! Studio 의 알맹이. 창과 웹 화면을 모른다. 그래서 창 없이 시험할 수 있다.
//!
//! folder   연 프로젝트 하나: 울타리 안의 파일과 기계의 검수
//! player   게임 하나를 제 박자로 돌리는 줄기: 입력을 받고 화면과 소리를 낸다
//! preview  화면 한 장을 웹 화면으로 건네는 자리
//! desk     셋을 묶는다: 열기, 실행, 중지, 그리고 지금의 상태
//!
//! 창과 단추를 잇는 것은 main.rs 이고, 엔진은 moru 라이브러리다. 엔진은 Studio 를 모른다.

pub mod desk;
pub mod folder;
pub mod player;
pub mod preview;
