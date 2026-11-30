//! 内核在高地址入口接管本核的启动页表。

use core::arch::asm;

use moa_boot::BootInfo;

/// 将加载器准备的本核私有 RAM 恒等映射安装到 `TTBR0_EL1`。
/// 返回时，本核对加载器低地址映射的 TLB 缓存和在途访存均已同步。
///
/// # Safety
/// 须由本核在 EL1 启动期间调用，保持异常屏蔽，使用高地址代码、栈和异常向量。
/// `info` 须在高地址可读，其根表及 PUD 须由加载器按启动协议填好并发布，
/// 直至本核替换此映射并同步 TLB 才可回收。
#[moa_sec_macros::init]
pub unsafe fn install_ttbr0(info: &BootInfo) {
    const TCR_EPD0: u64 = 1 << 7;

    // SAFETY: 调用者已脱离低地址执行环境。先禁止新的低地址页表遍历，
    // 再清除本核的旧翻译（含全局项），最后启用新根。其他核可继续使用加载器页表。
    unsafe {
        asm!(
            "dsb ish",
            "mrs {tcr}, tcr_el1",
            "orr {tcr}, {tcr}, #{epd0}",
            "msr tcr_el1, {tcr}",
            "isb",
            "tlbi vmalle1",
            "dsb nsh",
            "isb",
            "msr ttbr0_el1, {root}",
            "isb",
            "bic {tcr}, {tcr}, #{epd0}",
            "msr tcr_el1, {tcr}",
            "isb",
            root = in(reg) info.idmap_pgd.value(),
            tcr = out(reg) _,
            epd0 = const TCR_EPD0,
            options(nostack, preserves_flags),
        );
    }
}
