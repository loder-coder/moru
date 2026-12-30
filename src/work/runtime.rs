//! 실행기: 지시 하나를 받아 AI 를 켜고, 일어난 일을 흘려 보내고, 멈추라면 멈춘다. 그것이 전부다.
//!
//! 무엇을 만드는지, 누구의 역할인지, 다 되었는지, 승인이 필요한지는 모른다. 그것은 조율자의 일이다.
//! 그래서 넘기는 지시(Order)에는 작업도 정의도 없고, 글과 도구와 자리와 한도만 있다.

use super::scope::Pattern;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;

/// 실행기에 넘기는 것 전부
#[derive(Clone, Debug)]
pub struct Order {
    /// 일하는 폴더 (프로젝트)
    pub dir: PathBuf,
    /// 이번 시도의 기록 폴더. 실행기가 AI 에게 넘길 파일이 필요하면 여기에 둔다
    pub run: PathBuf,
    /// 늘 지킬 것: 역할 글과 규칙
    pub system: String,
    /// 이번에 할 일
    pub ask: String,
    /// `files` 와 `moru:이름`
    pub tools: Vec<String>,
    /// `files` 로 쓸 수 있는 자리
    pub writes: Vec<Pattern>,
    /// 끝나고 낼 보고의 꼴 (JSON Schema)
    pub report: Value,
    pub model: Option<String>,
    /// 여기까지 쓰면 실행기 스스로도 멈춘다. 없으면 조율자의 시간과 횟수만 본다
    pub cost_usd: Option<f64>,
}

/// 쓸 수 있는 실행기
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Ready {
    pub name: String,
    pub version: String,
    /// 쓴 만큼 돈이 나가는 로그인인가
    pub billed: bool,
}

/// 일하는 동안 일어난 일. 줄마다 하나씩 기록된다
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    Started {
        name: String,
        version: String,
        model: String,
        billed: bool,
    },
    Text {
        text: String,
    },
    ToolCall {
        id: String,
        /// 실행기마다 다른 이름을 고르게 한 것: `moru:check`, 그 밖의 것은 그대로
        tool: String,
        input: Value,
    },
    ToolResult {
        id: String,
        ok: bool,
        text: String,
    },
    Usage {
        input: u64,
        output: u64,
        /// 정가로 친 값. 지금까지의 합이다
        cost_usd: Option<f64>,
    },
    Warning {
        text: String,
    },
    Error {
        text: String,
    },
    /// AI 가 다 했다고 함. 보고는 AI 의 말일 뿐이다
    Completed {
        text: String,
        report: Option<Value>,
    },
    Cancelled,
    /// 말은 없지만 살아 있다. 기록하지 않는다
    #[serde(skip)]
    Alive,
}

/// 돌고 있는 시도 하나. 놓으면 멈춘다
pub struct Run {
    /// 통로가 닫히면 끝난 것이다. Completed 나 Cancelled 나 Error 없이 닫히면 비정상 종료다
    pub events: Receiver<Event>,
    /// 멈춘다. 딸린 프로세스까지 모두 끝난 뒤에 돌아온다. 이미 끝났으면 아무것도 하지 않는다
    pub stop: Box<dyn FnMut() + Send>,
}

impl Drop for Run {
    fn drop(&mut self) {
        (self.stop)();
    }
}

pub trait AgentRuntime: Send + Sync {
    /// 설치되어 있고 로그인되어 있는가
    fn available(&self) -> Result<Ready, String>;
    fn start(&self, order: &Order) -> Result<Run, String>;
}
