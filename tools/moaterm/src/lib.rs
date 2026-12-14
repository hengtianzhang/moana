//! 宿主工具共用的终端展示与子进程执行。
//!
//! [`Runner`] 按顺序执行 [`Step`]。首个失败会停止运行，其余步骤计为跳过。
//!
//! 默认模式为每步记录日志，并显示进度、耗时和结果。
//! 失败时显示诊断摘要与日志路径。非终端环境以普通文本输出结果和汇总。
//!
//! 详细模式直接显示子进程输出和进程内操作发出的消息。

mod capture;
mod display;
mod runner;
mod summary;

pub use runner::{Report, Runner, Step, StepOutput};
