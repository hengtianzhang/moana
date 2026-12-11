//! 从 `Frame` 和 `VSpace` 维护缓存，然后执行刚写入的指令。
//! 提供 `fw_cfg` 设备页的配置须通过 `opt/moana/cache` 交付 `moana-dma` 数据。

#![no_std]
#![cfg_attr(not(test), no_main)]

mod dma;

use core::ptr;

use moana_std::cap::{self, CapRights, VmAttributes};
use moana_std::moa::sizes::Sizes;
use qsupport::{Setup, boot_info};

const BASE: usize = usize::SZ_32M;

// AArch64 的 movz w0, #imm 和 ret，共两条指令。
const MOVZ_W0: u32 = 0x5280_0000;
const RET: u32 = 0xd65f_03c0;
const IMMEDIATE_SHIFT: u32 = 5;

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(|| {
        if qruntime::cpuid() == 0 {
            // SAFETY: 核心独占代码测试页、设备和 DMA 缓冲区。
            unsafe {
                let mut setup = Setup::new(boot_info(), qruntime::first_free_slot());
                demonstrate(&mut setup);
                dma::demonstrate(&mut setup);
            }
            qruntime::println!("cache: PASS");
        }
    });
}

unsafe fn demonstrate(setup: &mut Setup) {
    // SAFETY: 只在同步之后执行完整指令，重映射发生在两次调用之间。
    unsafe {
        let base = BASE as u64;
        let space = Setup::vspace();
        let frame = setup.page(base);
        let data = ptr::with_exposed_provenance_mut::<u64>(BASE);
        let bytes = size_of::<u64>() as u64;
        let end = base + bytes;

        data.write_volatile(31);
        cap::page_clean_data(frame, 0, bytes).expect("Frame clean");
        cap::page_invalidate_data(frame, 0, bytes).expect("Frame invalidate");
        assert_eq!(data.read_volatile(), 31);
        data.write_volatile(32);
        cap::page_clean_invalidate_data(frame, 0, bytes).expect("Frame clean+invalidate");
        assert_eq!(data.read_volatile(), 32);

        data.write_volatile(41);
        cap::vspace_clean_data(space, base, end).expect("VSpace clean");
        cap::vspace_invalidate_data(space, base, end).expect("VSpace invalidate");
        assert_eq!(data.read_volatile(), 41);
        data.write_volatile(42);
        cap::vspace_clean_invalidate_data(space, base, end).expect("VSpace clean+invalidate");
        assert_eq!(data.read_volatile(), 42);

        let code = data.cast::<u32>();
        code.write_volatile(MOVZ_W0 | (7 << IMMEDIATE_SHIFT));
        code.add(1).write_volatile(RET);
        cap::page_unify_instruction(frame, 0, bytes).expect("Frame instruction unify");
        cap::page_map(frame, space, base, CapRights::READ, VmAttributes::DEFAULT)
            .expect("make code executable");
        assert_eq!(execute(), 7);

        cap::page_map(frame, space, base, CapRights::READ | CapRights::WRITE, VmAttributes::UXN)
            .expect("make code writable");
        code.write_volatile(MOVZ_W0 | (19 << IMMEDIATE_SHIFT));
        cap::vspace_unify_instruction(space, base, end).expect("VSpace instruction unify");
        cap::page_map(frame, space, base, CapRights::READ, VmAttributes::DEFAULT)
            .expect("make rewritten code executable");
        assert_eq!(execute(), 19);
        qruntime::println!(
            "  Frame and VSpace: clean, invalidate, clean+invalidate, unify; 7 -> 19"
        );
    }
}

unsafe fn execute() -> u32 {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            // SAFETY: 调用者已安装两条已同步的指令，它们符合无参返回 u32 的调用约定。
            let function = unsafe { core::mem::transmute::<usize, fn() -> u32>(BASE) };
            function()
        }
        _ => { unreachable!() }
    }
}
