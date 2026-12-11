//! 内核入口，板型常量位于 `kernel/board.rs`。

#![no_std]
#![cfg_attr(not(test), no_main)]

#[moana::runtime]
struct Board;

include!(concat!(env!("OUT_DIR"), "/board.rs"));
