//! Register window test for the 16550 board-level configuration public interface.

#![feature(const_trait_impl)]

use moa_boot::MmioRanges;
use moa_uapi::PhysAddr;
use moana_ldr::config::{
    SerialBaudrate, SerialDataBits, SerialLineConfig, SerialParity, SerialStopBits,
    Uart16550Config, Uart16550IoWidth, Uart16550Registers,
};

const fn window(shift: u32, width: Uart16550IoWidth) -> (u64, u64) {
    let line = SerialLineConfig {
        clock_hz: 24_000_000,
        baudrate: SerialBaudrate::B115200,
        data_bits: SerialDataBits::Eight,
        parity: SerialParity::None,
        stop_bits: SerialStopBits::One,
    };
    let registers = Uart16550Registers { offset: 0x1000, shift, width };
    let uart = Uart16550Config::new(PhysAddr::from(0x1000), &registers, &line);
    let [range] = Uart16550Config::mmio_ranges(&uart) else {
        panic!("expected one UART register window");
    };
    (range.start.value(), range.end.value())
}

#[test]
fn register_window_includes_offset_stride_and_last_access_width() {
    assert_eq!(const { window(0, Uart16550IoWidth::Byte) }, (0x2000, 0x2008));
    assert_eq!(const { window(2, Uart16550IoWidth::HalfWord) }, (0x2000, 0x201e));
    assert_eq!(const { window(2, Uart16550IoWidth::Word) }, (0x2000, 0x2020));
}
