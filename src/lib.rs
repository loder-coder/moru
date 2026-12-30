//! moru 엔진: 언어, 검증기, 실행기, 켜 둔 게임, 그림 정리.
//! 명령줄(main.rs), MCP 서버(mcp.rs), 앞으로의 Studio 가 모두 이 라이브러리를 부른다.

// 오류(Diag)가 크지만 파일 하나에 몇 번뿐이고, 상자에 담으면 읽기만 어려워진다
#![allow(clippy::result_large_err)]

pub mod approval;
pub mod art;
pub mod audit;
pub mod bundle;
pub mod candidates;
pub mod check;
pub mod code;
pub mod diag;
pub mod fence;
pub mod help;
pub mod ir;
pub mod kernel;
pub mod ledger;
pub mod mcp;
pub mod past;
pub mod picture;
pub mod play;
pub mod plays;
pub mod project;
pub mod registry;
pub mod render;
pub mod review;
pub mod scaffold;
pub mod scene;
pub mod session;
pub mod sha;
pub mod sim;
pub mod snap;
pub mod solver;
pub mod sound;
pub mod syntax;
pub mod vc;
pub mod view;
pub mod vm;
pub mod watch;
pub mod work;

#[cfg(test)]
mod tests;
