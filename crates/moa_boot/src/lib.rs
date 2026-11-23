// SPDX-License-Identifier: Apache-2.0
//! 板型工具、加载器和内核共用的启动类型。

#![no_std]

mod psci;

pub use psci::PsciConduit;
