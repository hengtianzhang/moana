use crate::boot::{primary, secondary};
use crate::config::LdrConfig;

#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
unsafe extern "C" {
    static boot_pgd: u8;
    static boot_pud: u8;
    static boot_pgtables_end: u8;

    static _sbss: u8;
    static _ebss: u8;

    static __MOANA_LDR_BOOT_STACKS: u8;
}

/// 加载器裸机主核物理入口。
/// 由 [`runtime_ldr`](macro@crate::runtime_ldr) 生成的 `_head` 跳转进入。
///
/// # Safety
///
/// 只能由加载器启动汇编在 `AArch64` 裸机 `softfloat` 入口跳转到本符号。
/// 进入时须处于小端模式的 `EL1` 或 `EL2`，当前异常级的 `MMU` 和数据缓存须已关闭。
/// 从 `EL1` 进入时，异常须已屏蔽。
/// 加载器镜像须位于 `C::LOADER_RAM` 覆盖的恒等映射范围内。
#[doc(hidden)]
#[moa_sec_macros::naked]
#[moa_sec_macros::head]
pub unsafe extern "C" fn __entry<C: LdrConfig>() -> ! {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            core::arch::naked_asm!(
                "bl {entry_setup}",
                "bl {create_page_tables}",
                "bl {cpu_setup}",
                "adrp x1, {boot_pgd}",
                "bl {enable_mmu}",
                "ldr x8, ={primary_switched}",
                "br x8",
                entry_setup = sym entry_setup::<C>,
                create_page_tables = sym create_page_tables::<C>,
                cpu_setup = sym cpu_setup::<C>,
                boot_pgd = sym boot_pgd,
                enable_mmu = sym enable_mmu,
                primary_switched = sym primary_switched::<C>,
            )
        }
        _ => {
            // SAFETY: 此目标上的 entry_setup 只会触发 panic，不访问硬件。
            unsafe {
                entry_setup::<C>();
                create_page_tables::<C>();
                cpu_setup::<C>();
                enable_mmu();
                primary_switched::<C>()
            }
        }
    }
}

/// 加载器裸机从核物理入口，可作为 `PSCI CPU_ON` 的入口地址。
///
/// # Safety
/// `C` 须与生成 `_head` 和启动栈数组的板型一致。
/// 启动方须先发布主核建立的页表、静态数据、串口和中断控制器全局配置。
/// 从核须在小端 `EL1` 或 `EL2` 进入，MMU 和数据缓存关闭，异常已屏蔽。
/// `x0` 须为本核在 `C::CPU_MAP` 中的下标，同时也是本核独占的启动栈槽号。
#[doc(hidden)]
#[moa_sec_macros::naked]
#[moa_sec_macros::head]
pub(crate) unsafe extern "C" fn __secondary_entry<C: LdrConfig>() -> ! {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            core::arch::naked_asm!(
                // PSCI 将逻辑 CPU 编号传入 x0。用 x20 保留该编号，跨过本核初始化调用。
                "mov x20, x0",
                "bl {entry_setup}",
                "bl {cpu_setup}",

                // x0 由 cpu_setup 留下 SCTLR_EL1，x1 传主核建好的 PGD 物理地址。
                "adrp x1, {boot_pgd}",
                "bl {enable_mmu}",
                "mov x0, x20",
                "ldr x8, ={secondary_switched}",
                "br x8",

                entry_setup = sym entry_setup::<C>,
                cpu_setup = sym cpu_setup::<C>,
                boot_pgd = sym boot_pgd,
                enable_mmu = sym enable_mmu,
                secondary_switched = sym secondary_switched::<C>,
            )
        }
        _ => {
            // SAFETY: 此目标上的 secondary_switched 直接报告不支持。
            unsafe { secondary_switched::<C>() }
        }
    }
}

/// 初始化入口状态并返回到 `EL1h`。
/// 从 `EL2` 调用且板型启用 `GICv3` 时，检查 CPU 是否提供系统寄存器接口。
/// 检查失败时屏蔽异常并停在错误循环，`w0` 为零。
///
/// # Safety
///
/// 裸机目标上须从 `EL1` 或 `EL2` 以小端模式调用，且 `x30` 包含物理返回地址。
/// 当前异常级的 MMU 和数据缓存须已关闭。
/// 从 `EL1` 调用时，必须已屏蔽异常。
#[moa_sec_macros::naked]
#[moa_sec_macros::head]
unsafe extern "C" fn entry_setup<C: LdrConfig>() {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use super::regs;
            use super::trap::__boot_panic;

            core::arch::naked_asm!(
                // SPSel.SP=1 选择当前异常级的栈指针。
                "msr SPSel, #1",
                "mrs x0, CurrentEL",
                "cmp x0, #{CurrentEL_EL2}",
                "b.eq 1f",

                // 已在 EL1 时，配置 SCTLR_EL1 后直接返回。
                "ldr x0, ={SCTLR_EL1_RES1_OR_ENDIAN}",
                "msr sctlr_el1, x0",
                "isb",
                "ret",

                "1:",
                // HCR_EL2.RW（位 31）置 1，使 EL1 运行于 AArch64。
                // 其余位清零，其中 VM=0 关闭阶段 2 地址翻译。
                "mov x0, #(1 << 31)",
                "msr hcr_el2, x0",

                // CPTR_EL2.TFP=0，关闭 EL2 对 FP 和 SIMD 的陷入控制。
                // CPTR_EL2.TZ=1，在支持 SVE 的 CPU 上仍会捕获 SVE 访问。
                "mov x0, #0x33FF",
                "msr cptr_el2, x0",

                // CNTHCTL_EL2 的 EL1PCTEN 和 EL1PCEN 置 1，允许 EL1 访问物理计数器和定时器。
                "mrs x0, cnthctl_el2",
                "orr x0, x0, #3",
                "msr cnthctl_el2, x0",
                // 清零虚拟计数器偏移和阶段 2 页表基址。
                "msr cntvoff_el2, xzr",
                "msr vttbr_el2, xzr",

                // 板型启用 GICv3 时，读取 ID_AA64PFR0_EL1.GIC（位 27:24）检查接口支持。
                ".if {HAS_GICV3}",
                "mrs x0, id_aa64pfr0_el1",
                "ubfx x0, x0, #24, #4",
                "cbz x0, {boot_panic}",

                // ICC_SRE_EL2 的 SRE 和 Enable 置 1，允许 EL1 使用系统寄存器接口。
                "mrs x0, icc_sre_el2",
                "orr x0, x0, #1",
                "orr x0, x0, #8",
                "msr icc_sre_el2, x0",
                "isb",
                ".endif",

                // 将两个异常级的 SCTLR 初始化为小端、MMU 和缓存关闭的状态。
                "ldr x0, ={SCTLR_EL2_RES1_OR_ENDIAN}",
                "msr sctlr_el2, x0",
                "ldr x0, ={SCTLR_EL1_RES1_OR_ENDIAN}",
                "msr sctlr_el1, x0",

                // SPSR_EL2 选择 EL1h 并设置 DAIF 屏蔽位，ELR_EL2 保存返回地址。
                "ldr x0, ={SPSR_VAL}",
                "msr spsr_el2, x0",
                "msr elr_el2, lr",
                "eret",

                CurrentEL_EL2 = const regs::CURRENT_EL_EL2,
                SCTLR_EL1_RES1_OR_ENDIAN = const regs::SCTLR_EL1_INITIAL,
                SCTLR_EL2_RES1_OR_ENDIAN = const regs::SCTLR_EL2_INITIAL,
                SPSR_VAL = const regs::PSR_EL1H_MASKED,
                HAS_GICV3 = const C::HAS_GICV3 as u8,
                boot_panic = sym __boot_panic,
            )
        }
        _ => {
            use core::any::type_name;

            unreachable!(
                "loader configuration {} requires an AArch64 bare-metal softfloat target",
                type_name::<C>()
            )
        }
    }
}

/// 用 1 GiB 块恒等映射 RAM 的地址包络，并紧接着映射 Device 的地址包络。
///
/// # Safety
/// 须由启动汇编在 MMU 和数据缓存关闭时调用。
/// 链接器预留的页表区须可写且未被其他核使用。
#[moa_sec_macros::naked]
#[moa_sec_macros::head]
unsafe extern "C" fn create_page_tables<C: LdrConfig>() {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use crate::mmap::{
                BOOT_MM_DEVICEFLAGS, BOOT_MM_NORMALFLAGS, BootMappings, DESC_TABLE, ENTRY_SIZE, PAGE_SIZE,
            };

            core::arch::naked_asm!(
                "mov x28, lr",

                // 无效化页表区的旧缓存行。
                "adrp x0, {boot_pgd}",
                "adrp x1, {boot_pgtables_end}",
                "sub x1, x1, x0",
                "bl {inval_dcache}",

                // 清零 PGD 和三张预留的 PUD，未使用的表项保持无效。
                "adrp x0, {boot_pgd}",
                "adrp x1, {boot_pgtables_end}",
                "sub x1, x1, x0",
                "1: stp xzr, xzr, [x0], #16",
                "stp xzr, xzr, [x0], #16",
                "stp xzr, xzr, [x0], #16",
                "stp xzr, xzr, [x0], #16",
                "subs x1, x1, #64",
                "b.ne 1b",

                // 为 RAM 和 Device 使用的连续 PGD 表项挂上 PUD。
                "adrp x0, {boot_pgd}",
                "adrp x1, {boot_pud}",
                "orr x2, x1, #{DESC_TABLE}",
                "add x0, x0, #{FIRST_PGD_OFFSET}",
                ".rept {PUD_COUNT}",
                "str x2, [x0], #{ENTRY_SIZE}",
                "add x2, x2, #{PAGE_SIZE}",
                ".endr",

                // 各张 PUD 在内存中连续，填到表尾时直接接着写下一张。
                "add x0, x1, #{FIRST_PUD_OFFSET}",
                "ldr x1, ={FIRST_RAM_BLOCK}",
                "ldr x2, ={LAST_RAM_BLOCK}",
                "mov x3, #{BOOT_MM_NORMALFLAGS}",
                "bl {map_memory_fn}",

                // map_memory 返回时，x0 已指向 RAM 之后的第一个表项。
                ".if {HAS_DEVICE}",
                "ldr x1, ={FIRST_DEVICE_BLOCK}",
                "ldr x2, ={LAST_DEVICE_BLOCK}",
                "ldr x3, ={BOOT_MM_DEVICEFLAGS}",
                "bl {map_memory_fn}",
                ".endif",

                // 排序页表写入，再无效化可能被推测取入的缓存行。
                "adrp x0, {boot_pgd}",
                "adrp x1, {boot_pgtables_end}",
                "sub x1, x1, x0",
                "dmb sy",
                "bl {inval_dcache}",

                "ret x28",
                ".ltorg",

                boot_pgd = sym boot_pgd,
                boot_pud = sym boot_pud,
                boot_pgtables_end = sym boot_pgtables_end,
                inval_dcache = sym __inval_dcache_area,
                map_memory_fn = sym __map_memory,
                PAGE_SIZE = const PAGE_SIZE,
                ENTRY_SIZE = const ENTRY_SIZE,
                DESC_TABLE = const DESC_TABLE,
                BOOT_MM_NORMALFLAGS = const BOOT_MM_NORMALFLAGS,
                BOOT_MM_DEVICEFLAGS = const BOOT_MM_DEVICEFLAGS,
                FIRST_RAM_BLOCK = const BootMappings::for_loader::<C>().ram.first,
                LAST_RAM_BLOCK = const BootMappings::for_loader::<C>().ram.last,
                FIRST_PGD_OFFSET = const BootMappings::for_loader::<C>().first_pgd_offset,
                FIRST_PUD_OFFSET = const BootMappings::for_loader::<C>().first_pud_offset,
                PUD_COUNT = const BootMappings::for_loader::<C>().pud_count,
                HAS_DEVICE = const BootMappings::for_loader::<C>().device.is_some() as u8,
                FIRST_DEVICE_BLOCK = const match BootMappings::for_loader::<C>().device {
                    Some(device) => device.first,
                    None => 0,
                },
                LAST_DEVICE_BLOCK = const match BootMappings::for_loader::<C>().device {
                    Some(device) => device.last,
                    None => 0,
                },
            )
        }
        _ => {
            use core::any::type_name;

            use crate::mmap::{BOOT_MM_DEVICEFLAGS, BOOT_MM_NORMALFLAGS, BootMappings, DESC_TABLE};

            let _ = (BOOT_MM_DEVICEFLAGS, BOOT_MM_NORMALFLAGS, DESC_TABLE);
            let _ = || {
                let layout = BootMappings::for_loader::<C>();
                (layout.ram, layout.device, layout.first_pgd_offset, layout.first_pud_offset, layout.pud_count)
            };
            unreachable!(
                "loader configuration {} requires an AArch64 bare-metal softfloat target",
                type_name::<C>()
            )
        }
    }
}

/// 初始化 `EL1` 的转换控制和内存属性，在 `x0` 留下开启 MMU 要用的 `SCTLR_EL1`。
///
/// # Safety
/// 须由启动汇编在 `EL1` 调用，且 MMU 和数据缓存仍关闭，异常已屏蔽。
#[moa_sec_macros::naked]
#[moa_sec_macros::head]
unsafe extern "C" fn cpu_setup<C: LdrConfig>() {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use super::regs;
            use super::trap::__boot_panic;
            use crate::mmap::MAIR_ATTR;

            core::arch::naked_asm!(
                // 清除本核 EL1 的旧地址翻译。
                "tlbi vmalle1",
                "dsb nsh",

                // softfloat 加载器关闭 FP/SIMD 访问，并禁止 EL0 访问调试 DCC。
                "msr cpacr_el1, xzr",
                "mov x0, #{MDSCR_EL1_TDCC}",
                "msr mdscr_el1, x0",
                "isb",

                // PMUVer 为 0 表示未实现，为 0xf 表示实现定义的 PMU。
                // 实现架构 PMU 时清零 PMUSERENR_EL0，禁止 EL0 直接访问。
                "mrs x0, id_aa64dfr0_el1",
                "ubfx x0, x0, #{PMUVER_SHIFT}, #4",
                "cmp x0, #{PMUVER_NI}",
                "ccmp x0, #{PMUVER_IMP_DEF}, #4, ne",
                "b.eq 1f",
                "msr pmuserenr_el0, xzr",
                "1:",

                // 为页表中的 Normal 和 Device 描述符安装对应的内存属性。
                "ldr x5, ={MAIR_ATTR}",
                "msr mair_el1, x5",

                // x0 留给后续开启 MMU 的阶段，x10 保存页表遍历配置。
                "ldr x0, ={SCTLR_EL1_SET}",
                "ldr x10, ={TCR_FLAGS}",

                // 核验 4 KiB 粒度以及板型配置所需的物理地址位宽。
                "mrs x5, id_aa64mmfr0_el1",
                "sbfx x6, x5, #{TGRAN_SHIFT}, #4",
                "cmp x6, #0",
                "b.lt {boot_panic}",
                "ubfx x5, x5, #{PARANGE_SHIFT}, #4",
                "cmp x5, #{TCR_IPS}",
                "b.lo {boot_panic}",

                "msr tcr_el1, x10",
                "isb",
                "ret",

                boot_panic = sym __boot_panic,
                MDSCR_EL1_TDCC = const regs::MDSCR_EL1_TDCC,
                PMUVER_SHIFT = const regs::ID_AA64DFR0_PMUVER_SHIFT,
                PMUVER_NI = const regs::ID_AA64DFR0_PMUVER_NI,
                PMUVER_IMP_DEF = const regs::ID_AA64DFR0_PMUVER_IMP_DEF,
                MAIR_ATTR = const MAIR_ATTR,
                SCTLR_EL1_SET = const regs::SCTLR_EL1_SET,
                TCR_FLAGS = const (regs::TCR_FLAGS | (regs::pa_range(C::PA_BITS) << regs::TCR_IPS_SHIFT)),
                TCR_IPS = const regs::pa_range(C::PA_BITS),
                TGRAN_SHIFT = const regs::ID_AA64MMFR0_TGRAN_SHIFT,
                PARANGE_SHIFT = const regs::ID_AA64MMFR0_PARANGE_SHIFT,
            )
        }
        _ => {
            use core::any::type_name;

            use crate::mmap::MAIR_ATTR;

            let _ = MAIR_ATTR;
            unreachable!(
                "loader configuration {} requires an AArch64 bare-metal softfloat target",
                type_name::<C>()
            )
        }
    }
}

/// 安装 `TTBR0_EL1`，开启 MMU 和缓存后返回。
///
/// # Safety
/// 调用前须完成 `cpu_setup` 和页表初始化。
/// `x0` 为准备好的 `SCTLR_EL1` 值，`x1` 为 `PGD` 物理基址。
/// `PGD` 须按 4 KiB 对齐，且启动代码和返回地址须位于恒等映射范围内。
#[moa_sec_macros::naked]
#[moa_sec_macros::head]
unsafe extern "C" fn enable_mmu() {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            core::arch::naked_asm!(
                "msr ttbr0_el1, x1",
                "isb",
                "msr sctlr_el1, x0",
                "isb",
                "ic iallu",
                "dsb nsh",
                "isb",
                "ret",
            )
        }
        _ => {
            unreachable!("enabling the loader MMU requires an AArch64 bare-metal softfloat target")
        }
    }
}

/// 在 MMU 关闭时无效化指定范围的数据缓存。
///
/// # Safety
/// 启动汇编须在 `x0` 传入起始地址，在 `x1` 传入字节数。
#[moa_sec_macros::naked]
#[moa_sec_macros::head]
unsafe extern "C" fn __inval_dcache_area() {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            core::arch::naked_asm!(
                "add x1, x1, x0",

                // 本核 CTR_EL0.DminLine（位 19:16）给出步长编码，字节数为 4 << DminLine。
                "mrs x3, ctr_el0",
                "ubfm x3, x3, #16, #19",
                "mov x2, #4",
                "lsl x2, x2, x3",

                // 部分覆盖的边界行用 DC CIVAC，先写回区间外同一行内的脏数据。
                "sub x3, x2, #1",
                "tst x1, x3",
                "bic x1, x1, x3",
                "b.eq 1f",
                "dc civac, x1",
                "1: tst x0, x3",
                "bic x0, x0, x3",
                "b.eq 2f",
                "dc civac, x0",
                "b 3f",

                // 完整覆盖的缓存行用 DC IVAC，最后等待缓存维护完成。
                "2: dc ivac, x0",
                "3: add x0, x0, x2",
                "cmp x0, x1",
                "b.lo 2b",
                "dsb sy",
                "ret",
            )
        }
        _ => {
            unreachable!("data cache invalidation requires an AArch64 bare-metal softfloat target")
        }
    }
}

/// 从指定 PUD 表项开始，连续写入 1 GiB 块描述符。
/// 返回时 `x0` 指向最后一个已写入表项的下一项。
///
/// # Safety
/// `x0` 指向第一个可写表项，后续表项须连续且有足够空间。
/// `x1`、`x2` 分别为首尾物理块的基址，均须按 1 GiB 对齐且首块不大于尾块。
/// `x3` 为块描述符属性，须与输出地址字段分离。
#[moa_sec_macros::naked]
#[moa_sec_macros::head]
unsafe extern "C" fn __map_memory() {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use crate::mmap::{ENTRY_SIZE, PUD_BLOCK_SIZE};

            core::arch::naked_asm!(
                "mov x4, #{PUD_BLOCK_SIZE}",
                "1: orr x5, x1, x3",
                "str x5, [x0], #{ENTRY_SIZE}",
                "add x1, x1, x4",
                "cmp x1, x2",
                "b.ls 1b",
                "ret",
                PUD_BLOCK_SIZE = const PUD_BLOCK_SIZE,
                ENTRY_SIZE = const ENTRY_SIZE,
            )
        }
        _ => {
            unreachable!("boot memory mapping requires an AArch64 bare-metal softfloat target")
        }
    }
}

/// MMU 开启后初始化主核的栈、异常向量和静态数据。
///
/// # Safety
/// 须由启动主核在 `EL1h` 下跳入，且 MMU 和缓存已开启。
/// 加载器镜像和 BSS 须处于恒等映射范围内，其他核尚未访问 BSS。
#[moa_sec_macros::naked]
#[moa_sec_macros::head]
unsafe extern "C" fn primary_switched<C: LdrConfig>() -> ! {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use core::mem::size_of;

            use crate::mmap::{BOOT_MMIO_OFFSET, BootMappings};
            use crate::stack::__BootStack;

            use super::trap::{__boot_panic, boot_vectors};

            core::arch::naked_asm!(
                // 此时从核尚未启动，暂借数组中的一个槽来调用 CPU 编号查找函数。
                "adrp x19, {boot_stacks}",
                "add x19, x19, :lo12:{boot_stacks}",
                "add sp, x19, #{BOOT_STACK_SIZE}",

                // 安装启动期异常向量。
                "adrp x8, {boot_vectors}",
                "add x8, x8, :lo12:{boot_vectors}",
                "msr vbar_el1, x8",
                "isb",

                // 链接器将 BSS 的起止地址都按 64 字节对齐。
                "adrp x0, {_sbss}",
                "add x0, x0, :lo12:{_sbss}",
                "adrp x1, {_ebss}",
                "add x1, x1, :lo12:{_ebss}",
                "subs x1, x1, x0",
                "b.eq 2f",
                "1: stp xzr, xzr, [x0], #16",
                "stp xzr, xzr, [x0], #16",
                "stp xzr, xzr, [x0], #16",
                "stp xzr, xzr, [x0], #16",
                "subs x1, x1, #64",
                "b.ne 1b",

                // 偏移也在 BSS 中，清零结束后再写入。
                "2: adrp x0, {mmio_offset}",
                "ldr x1, ={DEVICE_OFFSET}",
                "str x1, [x0, :lo12:{mmio_offset}]",
                "dsb ishst",

                // 按本核 MPIDR affinity 得到逻辑 CPU 编号，再切换到它的专属栈槽。
                "bl {boot_cpuid}",
                "cmn x0, #1",
                "b.eq {boot_panic}",
                "add x5, x0, #1",
                "add x4, x19, x5, lsl #{BOOT_STACK_SHIFT}",
                "mov sp, x4",

                "mov x29, xzr",
                "mov x30, xzr",
                "b {primary}",

                boot_stacks = sym __MOANA_LDR_BOOT_STACKS,
                BOOT_STACK_SIZE = const size_of::<__BootStack>(),
                BOOT_STACK_SHIFT = const size_of::<__BootStack>().trailing_zeros(),
                boot_vectors = sym boot_vectors,
                _sbss = sym _sbss,
                _ebss = sym _ebss,
                mmio_offset = sym BOOT_MMIO_OFFSET,
                DEVICE_OFFSET = const BootMappings::for_loader::<C>().device_offset,
                boot_cpuid = sym boot_cpuid::<C>,
                boot_panic = sym __boot_panic,
                primary = sym primary::<C>,
            )
        }
        _ => {
            use crate::mmap::{BOOT_MMIO_OFFSET, BootMappings};

            let _ = &raw const BOOT_MMIO_OFFSET;
            let _ = || BootMappings::for_loader::<C>().device_offset;
            let cpuid = boot_cpuid::<C>();
            // SAFETY: 此目标上的 boot_cpuid 只会报告不支持。
            unsafe { primary::<C>(cpuid) }
        }
    }
}

/// MMU 开启后为从核安装独占栈和启动期异常向量，再进入 Rust。
///
/// # Safety
/// 须由 `__secondary_entry` 在开启 MMU 的 `EL1h` 下跳入，`x0` 为本核的逻辑 CPU 编号。
#[moa_sec_macros::naked]
#[moa_sec_macros::head]
unsafe extern "C" fn secondary_switched<C: LdrConfig>() -> ! {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use core::mem::size_of;

            use crate::stack::__BootStack;

            use super::trap::{__boot_panic, boot_vectors};

            core::arch::naked_asm!(
                // 逻辑 CPU 编号就是栈槽下标，取该槽末尾作为向下增长的栈顶。
                "ldr x5, ={CPU_COUNT}",
                "cmp x0, x5",
                "b.hs {boot_panic}",
                "adrp x4, {boot_stacks}",
                "add x4, x4, :lo12:{boot_stacks}",
                "add x5, x0, #1",
                "add x4, x4, x5, lsl #{BOOT_STACK_SHIFT}",
                "mov sp, x4",

                // 每个核各自写入 VBAR_EL1，随后才进入可能触发 Rust panic 的代码。
                "adrp x8, {boot_vectors}",
                "add x8, x8, :lo12:{boot_vectors}",
                "msr vbar_el1, x8",
                "isb",

                "mov x29, xzr",
                "mov x30, xzr",
                // 保留 x0 中的逻辑 CPU 编号，作为 Rust 入口的第一个参数。
                "b {secondary}",

                boot_panic = sym __boot_panic,
                CPU_COUNT = const C::CPU_MAP.len(),
                boot_stacks = sym __MOANA_LDR_BOOT_STACKS,
                BOOT_STACK_SHIFT = const size_of::<__BootStack>().trailing_zeros(),
                boot_vectors = sym boot_vectors,
                secondary = sym secondary::<C>,
            )
        }
        _ => {
            // SAFETY: 此目标上的 secondary 在等待主核前报告不支持。
            unsafe { secondary::<C>(0) }
        }
    }
}

/// 根据主核的 MPIDR affinity 查找逻辑 CPU 编号，找不到时让启动汇编停等。
extern "C" fn boot_cpuid<C: LdrConfig>() -> usize {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use crate::cpus::{CpuMap, this_affinity};

            CpuMap::new::<C>().cpuid(this_affinity()).unwrap_or(usize::MAX)
        }
        _ => {
            use core::any::type_name;

            unreachable!(
                "loader configuration {} requires an AArch64 bare-metal softfloat target",
                type_name::<C>()
            )
        }
    }
}
