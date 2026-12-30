//! 작업 실행: AI 에게 일을 맡기고, 결과를 직접 확인하고, 실패를 다루고, 사람의 승인을 기다린다.
//! 무엇이 어디에 있는지는 docs/AGENT_CONTRACTS.md 에 있다.

pub mod brief;
pub mod claude;
pub mod clean;
pub mod contract;
pub mod coordinator;
pub mod fake;
pub mod guard;
pub mod judge;
pub mod pipe;
pub mod plan;
pub mod runtime;
pub mod scope;
pub mod tree;
