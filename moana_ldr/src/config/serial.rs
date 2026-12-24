// SPDX-License-Identifier: Apache-2.0
//! Loader serial port configuration.

use super::{Pl011Config, Uart16550Config};

/// Serial port type and hardware parameters for the board.
#[derive(Clone, Copy, Debug)]
pub enum SerialConfig {
    /// PL011 or firmware-prepared SBSA UART.
    Pl011(Pl011Config),
    /// 16550-compatible UART.
    Uart16550(Uart16550Config),
}
