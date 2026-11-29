// SPDX-License-Identifier: Apache-2.0
//! 加载器早期串口配置。

use crate::drivers::serial::{Pl011Config, Uart16550Config};

/// 板型的早期串口类型和硬件参数。
#[derive(Clone, Copy, Debug)]
pub enum EarlySerialConfig {
    /// PL011 或固件预配的 SBSA 串口。
    Pl011(Pl011Config),
    /// 16550 兼容串口。
    Uart16550(Uart16550Config),
}
