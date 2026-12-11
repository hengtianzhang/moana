//! 各种入口返回类型共用的构造、析构和退出流程。

#![no_std]

mod lifecycle;

pub use lifecycle::{complete_exit, enter_main};
