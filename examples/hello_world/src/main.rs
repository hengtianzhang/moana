//! 在 QEMU 的 PL011 串口输出一行，然后关闭虚拟机。

#![no_std]
#![cfg_attr(not(test), no_main)]

use core::{hint, ptr, slice};

use moana_std::boot::{BootMemory, BootMemoryKind, InitialCap, RootBootInfo};
use moana_std::cap::{self, Cap, CapPath, CapRights, ObjectType, VmAttributes};
use moana_std::ipc;
use moana_std::moa::mmio;

const UART: usize = 0x0050_0000;
const UART_FLAGS: usize = 0x18;
const UART_BUSY: u32 = 1 << 3;
const UART_TX_FULL: u32 = 1 << 5;

#[moana_std::main]
fn main(argument: usize) -> ! {
    // SAFETY: 根任务入口的 x0 指向本核的 RootBootInfo 和尾表。
    let info = unsafe { &*(argument as *const RootBootInfo) };
    if info.cpuid == 0 {
        // SAFETY: 示例板型把 PL011 页只交给 CPU0，保留 UART 用户虚拟地址。
        unsafe {
            map_uart(info);
            for &byte in b"Hello, Moana!\r\n" {
                while mmio::readl(UART + UART_FLAGS) & UART_TX_FULL != 0 {
                    hint::spin_loop();
                }
                mmio::writel(UART, u32::from(byte));
            }
            while mmio::readl(UART + UART_FLAGS) & UART_BUSY != 0 {
                hint::spin_loop();
            }
            cap::system_off(Cap::from(InitialCap::PowerControl.value())).expect("power off QEMU");
        }
    }
    // SAFETY: 其余核心已完成本示例，挂起各自的根任务直到关机。
    unsafe { cap::tcb_suspend(Cap::from(InitialCap::RootTcb.value())) }.expect("suspend root task");
    unreachable!("the completed root task was resumed")
}

unsafe fn map_uart(info: &RootBootInfo) {
    let table = ptr::from_ref(info).addr() + info.memory.offset as usize;
    // SAFETY: 内核提供已对齐且完整的启动内存表。
    let memory: &[BootMemory] = unsafe {
        slice::from_raw_parts(ptr::with_exposed_provenance(table), info.memory.count as usize)
    };
    let uart =
        memory.iter().find(|region| region.kind == BootMemoryKind::Device).expect("PL011 page");
    let cnode = CapPath { root: Cap::from(InitialCap::RootCNode.value()), index: 0, depth: 0 };
    let slot = info.first_free_slot;
    // SAFETY: 本线程独占初始 IPC buffer 和空槽，示例镜像留出了 UART 地址。
    unsafe {
        ipc::set_ipc_buffer(info.ipc_buffer);
        cap::untyped_retype(Cap::from(uart.slot), ObjectType::Page4K, 0, &cnode, slot, 1, 0)
            .expect("create PL011 frame");
        cap::page_map(
            Cap::from(slot),
            Cap::from(InitialCap::RootVSpace.value()),
            UART as u64,
            CapRights::READ | CapRights::WRITE,
            VmAttributes::UXN,
        )
        .expect("map PL011 frame");
    }
}
