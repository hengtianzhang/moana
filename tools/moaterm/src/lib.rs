//! 宿主工具共用的终端展示与子进程执行。
//!
//! 一次运行由若干 [`Step`] 组成，按顺序执行，首个失败即停止，其余步骤计为跳过：
//!
//! - 默认模式：子进程的 stdout、stderr 与进程内操作的进度和错误写入同一个日志文件。
//!   终端显示当前步骤的 spinner、已用时间和灰色的最新一行输出，下方是总进度条；
//!   步骤结束后留下一行对齐的结果，失败时附上第一条诊断和日志路径。
//! - 详细模式：终端显示子进程的原始输出与进程内操作发出的消息。
//!
//! 终端绘制由 `indicatif` 完成，颜色和 Unicode 图标由 `console` 按标准错误的终端能力判断；
//! 标准错误不是终端时不绘制进度，只输出结果行和汇总。

mod capture;
mod display;
mod runner;
mod summary;

pub use runner::{Report, Runner, Step, StepOutput};
