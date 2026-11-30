use super::loader::create_loader_tables;
use crate::boot::{primary, secondary};
use crate::config::LoaderConfig;

#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
unsafe extern "C" {
    static boot_pgd: u8;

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
/// 板型配置须已通过 [`__validate`](crate::config::__validate) 的静态校验。
/// 进入时须处于小端模式的 `EL1` 或 `EL2`，当前异常级的 `MMU` 和数据缓存须已关闭。
/// 从 `EL1` 进入时，异常须已屏蔽。
/// 加载器镜像须位于 `C::LOADER_RAM` 覆盖的恒等映射范围内。
#[doc(hidden)]
#[moa_sec_macros::naked]
#[moa_sec_macros::head]
pub unsafe extern "C" fn __entry<C: LoaderConfig>() -> ! {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use core::mem::size_of;

            use crate::stack::__BootStack;

            core::arch::naked_asm!(
                "bl {entry_setup}",
                // 从核尚未启动，临时用第一个栈槽在物理地址下调用 Rust。
                "adrp x9, {boot_stacks}",
                "add x9, x9, :lo12:{boot_stacks}",
                "add sp, x9, #{boot_stack_size}",
                "bl {boot_cpuid}",
                "mov x22, x0",
                "mov x1, x0",
                "adrp x0, {boot_pgd}",
                "bl {create_loader_tables}",
                "mov x20, x0",
                "mov x21, x1",
                "bl {cpu_setup}",
                "adrp x1, {boot_pgd}",
                "bl {enable_mmu}",
                "ldr x8, ={primary_switched}",
                "br x8",
                entry_setup = sym entry_setup::<C>,
                boot_stacks = sym __MOANA_LDR_BOOT_STACKS,
                boot_stack_size = const size_of::<__BootStack>(),
                boot_cpuid = sym boot_cpuid::<C>,
                create_loader_tables = sym create_loader_tables::<C>,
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
                create_loader_tables::<C>(0, boot_cpuid::<C>());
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
pub(crate) unsafe extern "C" fn __secondary_entry<C: LoaderConfig>() -> ! {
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
unsafe extern "C" fn entry_setup<C: LoaderConfig>() {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use super::regs;
            use super::trap::__boot_panic;
            use crate::config::IrqchipConfig;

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
                HAS_GICV3 = const matches!(C::IRQCHIP, IrqchipConfig::GicV3(_)) as u8,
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

/// 初始化 `EL1` 的转换控制和内存属性，在 `x0` 留下开启 MMU 要用的 `SCTLR_EL1`。
///
/// # Safety
/// 须由启动汇编在 `EL1` 调用，且 MMU 和数据缓存仍关闭，异常已屏蔽。
#[moa_sec_macros::naked]
#[moa_sec_macros::head]
unsafe extern "C" fn cpu_setup<C: LoaderConfig>() {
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

/// MMU 开启后初始化主核的栈、异常向量和静态数据。
///
/// # Safety
/// 须由启动主核在 `EL1h` 下跳入，且 MMU 和缓存已开启。
/// 加载器镜像和 BSS 须处于恒等映射范围内，其他核尚未访问 BSS。
/// 早期 Rust 已返回，借用的栈槽中无活跃栈帧。
/// `x20`、`x21` 分别携带 Device 地址偏移及已分配页表区间的末端。
/// `x22` 携带建表前确认的主核逻辑 CPU 编号。
#[moa_sec_macros::naked]
#[moa_sec_macros::head]
unsafe extern "C" fn primary_switched<C: LoaderConfig>() -> ! {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use core::mem::size_of;

            use crate::mmap::BOOT_MMIO_OFFSET;
            use crate::stack::__BootStack;

            use super::trap::boot_vectors;

            core::arch::naked_asm!(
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
                "str x20, [x0, :lo12:{mmio_offset}]",
                "dsb ishst",

                // 用建表前取得的逻辑 CPU 编号切换到主核的专属栈槽。
                "mov x0, x22",
                "adrp x19, {boot_stacks}",
                "add x19, x19, :lo12:{boot_stacks}",
                "add x5, x0, #1",
                "add x4, x19, x5, lsl #{BOOT_STACK_SHIFT}",
                "mov sp, x4",
                "mov x1, x21",

                "mov x29, xzr",
                "mov x30, xzr",
                "b {primary}",

                boot_stacks = sym __MOANA_LDR_BOOT_STACKS,
                BOOT_STACK_SHIFT = const size_of::<__BootStack>().trailing_zeros(),
                boot_vectors = sym boot_vectors,
                _sbss = sym _sbss,
                _ebss = sym _ebss,
                mmio_offset = sym BOOT_MMIO_OFFSET,
                primary = sym primary::<C>,
            )
        }
        _ => {
            use crate::mmap::BOOT_MMIO_OFFSET;

            let _ = &raw const BOOT_MMIO_OFFSET;
            let cpuid = boot_cpuid::<C>();
            // SAFETY: 此目标上的 boot_cpuid 只会报告不支持。
            unsafe { primary::<C>(cpuid, 0) }
        }
    }
}

/// MMU 开启后为从核安装独占栈和启动期异常向量，再进入 Rust。
///
/// # Safety
/// 须由 `__secondary_entry` 在开启 MMU 的 `EL1h` 下跳入，`x0` 为本核的逻辑 CPU 编号。
#[moa_sec_macros::naked]
#[moa_sec_macros::head]
unsafe extern "C" fn secondary_switched<C: LoaderConfig>() -> ! {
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

/// 根据主核的 MPIDR affinity 查找逻辑 CPU 编号，找不到时返回 `usize::MAX`。
extern "C" fn boot_cpuid<C: LoaderConfig>() -> usize {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use crate::config::CpuMap;
            use crate::cpus::this_affinity;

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
