//! 内核入口与板型配置。

#![no_std]
#![cfg_attr(not(test), no_main)]

#[moana::runtime]
struct Board;
