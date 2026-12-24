// SPDX-License-Identifier: Apache-2.0
//! Kernel's `GICv3` distributor, redistributor, and system register operations.

use core::iter;
use core::marker::PhantomData;

use moa_boot::{
    BootCpu, FIRST_SPI, GICR_ENABLE_LPIS, GICR_PENDBASER, GICR_PENDBASER_PTZ, GICR_PROPBASER,
    GicV3Config,
};
use moa_mmio::{readl_relaxed, readq_relaxed, writel_relaxed, writeq_relaxed};
use moa_sizes::Sizes;
use moa_time::Tick;
use moa_uapi::IpiNumber;

use super::common::{self, ICENABLER, wait_rwp};
use super::dispatch::{IrqAck, Irqchip};
use super::power::{self, IrqchipPower, LocalBank, SpiBank};
use crate::arch;
use crate::config::KernelConfig;

const GICD_IROUTER: usize = 0x6000;
const GICD_RWP: u32 = 1 << 31;
const GICR_RWP: u32 = 1 << 3;
const GICR_WAKER: usize = 0x14;
const GICR_PROCESSOR_SLEEP: u32 = 1 << 1;
const GICR_CHILDREN_ASLEEP: u32 = 1 << 2;
const GICR_SGI_OFFSET: usize = usize::SZ_64K;
const GICD_DS: u32 = 1 << 6;

const SGI_TARGET_LIST: u64 = u16::MAX as u64;
const SGI_INTID_SHIFT: u32 = 24;

/// SGI operands and affinity group indices saved by logical CPU number.
#[derive(Debug)]
pub(crate) struct SgiTarget {
    operand: u64,
    group: usize,
}

struct LpiTables {
    properties: u64,
    pending: u64,
}

pub(super) struct LocalSnapshot {
    bank: LocalBank,
    lpi_tables: Option<LpiTables>,
    control: u32,
    mask: u32,
    binary_point: u32,
    group1_enable: u64,
    group0_enable: Option<u64>,
}

pub(super) struct GicV3<C>(PhantomData<C>);

impl<C: KernelConfig> GicV3<C> {
    #[moa_sec_macros::init]
    pub(super) fn init_ipi(cpus: &[BootCpu], targets: &mut [SgiTarget]) -> usize {
        let mut count = 0;
        for (index, cpu) in cpus.iter().enumerate() {
            let operand = sgi_target(cpu.affinity);
            let affinity = operand & !SGI_TARGET_LIST;
            let existing = targets[..index]
                .iter()
                .find(|target| target.operand & !SGI_TARGET_LIST == affinity);
            let group = if let Some(target) = existing {
                target.group
            } else {
                let group = count;
                count += 1;
                group
            };
            targets[index] = SgiTarget { operand, group };
        }
        count
    }
}

impl<C: KernelConfig> Irqchip for GicV3<C> {
    type Config = GicV3Config;
    type IpiTarget = SgiTarget;

    #[inline(always)]
    unsafe fn acknowledge(_: &Self::Config) -> IrqAck {
        cfg_select! {
            all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                use core::arch::asm;

                let value: u64;
                // SAFETY: Local IRQs are masked. Only the exception entry path reads IAR.
                unsafe { asm!("mrs {}, icc_iar1_el1", out(reg) value, options(nostack)) };
                let intid = (value & 0xff_ffff) as u32;
                IrqAck { intid, token: intid }
            },
            _ => unreachable!(),
        }
    }

    #[inline(always)]
    unsafe fn handoff(_: &Self::Config, ack: IrqAck) {
        cfg_select! {
            all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                use core::arch::asm;

                // SAFETY: The token comes from this acknowledgement. With EOImode=1
                // this only drops priority.
                unsafe {
                    asm!("msr icc_eoir1_el1, {irq}", "isb", irq = in(reg) u64::from(ack.token), options(nostack));
                }
            },
            _ => {
                let _ = ack;
                unreachable!()
            },
        }
    }

    #[inline(always)]
    unsafe fn end(_: &Self::Config, token: u32) {
        cfg_select! {
            all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                use core::arch::asm;

                // SAFETY: The token identifies an active local interrupt whose priority
                // has already been dropped.
                unsafe {
                    asm!("msr icc_dir_el1, {irq}", "isb", irq = in(reg) u64::from(token), options(nostack));
                }
            },
            _ => {
                let _ = token;
                unreachable!()
            },
        }
    }

    #[inline(always)]
    unsafe fn pending(_: &Self::Config) -> u32 {
        cfg_select! {
            all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                use core::arch::asm;

                let irq: u64;
                // SAFETY: The system register interface is enabled. HPPIR only
                // checks for pending status.
                unsafe { asm!("mrs {}, icc_hppir1_el1", out(reg) irq, options(nostack)) };
                (irq & 0xff_ffff) as u32
            },
            _ => unreachable!(),
        }
    }

    #[inline(always)]
    unsafe fn mask(config: &Self::Config, cpuid: usize, intid: u32, timeout: Tick) {
        // SAFETY: The caller validated the interrupt ID. SGIs and PPIs use this
        // core's private redistributor.
        unsafe {
            if (intid as usize) < FIRST_SPI {
                let rd = redistributor::<C>(config, cpuid);
                common::set_masked(rd + GICR_SGI_OFFSET, intid, true);
                wait_rwp(rd, GICR_RWP, timeout);
            } else {
                let dist = Self::distributor(config);
                common::set_masked(dist, intid, true);
                wait_rwp(dist, GICD_RWP, timeout);
            }
        }
        moa_barrier::system_complete();
    }

    #[inline(always)]
    unsafe fn unmask(config: &Self::Config, cpuid: usize, intid: u32) {
        let base = if (intid as usize) < FIRST_SPI {
            redistributor::<C>(config, cpuid) + GICR_SGI_OFFSET
        } else {
            Self::distributor(config)
        };
        // SAFETY: The caller validated the interrupt ID. SGIs and PPIs use this
        // core's private redistributor.
        unsafe { common::set_masked(base, intid, false) };
    }

    fn encode_ipi<'a>(
        number: IpiNumber,
        mut targets: impl Iterator<Item = &'a Self::IpiTarget>,
        operands: &mut [u64],
    ) -> usize {
        let Some(first) = targets.next() else { return 0 };
        let intid = number.value() << SGI_INTID_SHIFT;
        if let [operand] = operands {
            *operand = targets.fold(intid | first.operand, |bits, target| bits | target.operand);
            return 1;
        }
        for target in iter::once(first).chain(targets) {
            operands[target.group] |= target.operand;
        }
        let mut count = 0;
        for group in 0..operands.len() {
            let operand = operands[group];
            if operand != 0 {
                operands[count] = operand | intid;
                count += 1;
            }
        }
        count
    }

    #[inline(always)]
    unsafe fn send_ipi(_config: &Self::Config, operands: &[u64], local_only: bool) {
        moa_barrier::inner_store_complete();
        for &operand in operands {
            // SAFETY: An operand is generated for each validated affinity group during the
            // configuration phase.
            unsafe { write_sgi(operand) };
        }
        moa_barrier::context_sync();
        if !local_only {
            moa_barrier::system_complete();
        }
    }
}

impl<C: KernelConfig> IrqchipPower for GicV3<C> {
    type LocalSnapshot = LocalSnapshot;
    type SpiRoutes = [u64; 32];

    const DISTRIBUTOR_RWP: u32 = GICD_RWP;
    const DISTRIBUTOR_GROUPS: u32 = 0b111;

    #[inline(always)]
    fn distributor(config: &Self::Config) -> usize {
        arch::phys_to_device::<C>(config.distributor())
    }

    unsafe fn mask_local(config: &Self::Config, cpuid: usize, mask: u32, timeout: Tick) {
        let rd = redistributor::<C>(config, cpuid);
        // SAFETY: This core has exclusive access to its local redistributor.
        unsafe {
            writel_relaxed(rd + GICR_SGI_OFFSET + ICENABLER, mask);
            wait_rwp(rd, GICR_RWP, timeout);
        }
    }

    unsafe fn save_local(config: &Self::Config, cpuid: usize) -> Self::LocalSnapshot {
        cfg_select! {
            all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                use core::arch::asm;

                let (control, mask, binary_point, group1_enable);
                // SAFETY: The current core has exclusive access to the enabled GICv3 interface.
                unsafe {
                    asm!("mrs {:x}, icc_ctlr_el1", "mrs {:x}, icc_pmr_el1", "mrs {:x}, icc_bpr1_el1",
                         "mrs {}, icc_igrpen1_el1", out(reg) control, out(reg) mask,
                         out(reg) binary_point, out(reg) group1_enable, options(nostack));
                    let rd = redistributor::<C>(config, cpuid);
                    let bank = LocalBank::save(rd + GICR_SGI_OFFSET);
                    let lpi_tables =
                        (readl_relaxed(rd) & GICR_ENABLE_LPIS != 0).then(|| LpiTables {
                            properties: readq_relaxed(rd + GICR_PROPBASER),
                            pending: readq_relaxed(rd + GICR_PENDBASER),
                        });
                    let group0_enable = if readl_relaxed(Self::distributor(config)) & GICD_DS != 0 {
                        let enabled: u64;
                        asm!("mrs {}, icc_igrpen0_el1", out(reg) enabled, options(nostack));
                        Some(enabled)
                    } else {
                        None
                    };
                    LocalSnapshot {
                        bank,
                        lpi_tables,
                        control,
                        mask,
                        binary_point,
                        group1_enable,
                        group0_enable,
                    }
                }
            },
            _ => {
                let _ = (config, cpuid);
                unreachable!()
            },
        }
    }

    unsafe fn quiesce_local(
        config: &Self::Config,
        cpuid: usize,
        saved: &Self::LocalSnapshot,
        timeout: Tick,
    ) -> bool {
        // SAFETY: This core saved its interface state. Firmware manages Group 0 on systems
        // with two security states.
        unsafe {
            quiesce_cpu_interface(saved.group0_enable.is_some());
            redist_sleep::<C>(config, redistributor::<C>(config, cpuid), true, timeout)
        }
    }

    unsafe fn restore_local(
        config: &Self::Config,
        cpuid: usize,
        saved: &Self::LocalSnapshot,
        timeout: Tick,
    ) {
        let rd = redistributor::<C>(config, cpuid);
        let sgi = rd + GICR_SGI_OFFSET;
        // SAFETY: This core has exclusive access to the redistributor. Restore local interrupts and
        // the CPU interface after wakeup completes.
        unsafe {
            if !redist_sleep::<C>(config, rd, false, timeout) {
                arch::__halt();
            }
            enable_system_registers();
            saved.bank.restore(sgi, |pending| {
                if pending != 0 {
                    writel_relaxed(sgi + common::ISPENDR, pending);
                }
            });
            wait_rwp(rd, GICR_RWP, timeout);
            if let Some(tables) = saved.lpi_tables.as_ref() {
                let control = readl_relaxed(rd);
                if control & GICR_ENABLE_LPIS == 0 {
                    writeq_relaxed(rd + GICR_PROPBASER, tables.properties);
                    writeq_relaxed(rd + GICR_PENDBASER, tables.pending & !GICR_PENDBASER_PTZ);
                    moa_barrier::system_complete();
                    writel_relaxed(rd, control | GICR_ENABLE_LPIS);
                    if !common::wait_bits(
                        rd,
                        GICR_ENABLE_LPIS | GICR_RWP,
                        GICR_ENABLE_LPIS,
                        timeout,
                    ) {
                        arch::__halt();
                    }
                }
            }
            restore_cpu_interface(saved);
        }
        moa_barrier::system_complete();
    }

    #[moa_sec_macros::init]
    unsafe fn save_distributor_config(
        config: &Self::Config,
        irq_count: usize,
        banks: &mut [SpiBank<Self::SpiRoutes>],
    ) {
        let base = Self::distributor(config);
        // SAFETY: This core has exclusive access to the distributor. GICv3 uses 64-bit affinity
        // routing registers.
        unsafe {
            power::save_distributor_config(base, irq_count, banks, |irq, count, routes| {
                for (offset, route) in routes[..count].iter_mut().enumerate() {
                    *route = readq_relaxed(base + GICD_IROUTER + (irq + offset) * 8);
                }
            });
        }
    }

    unsafe fn restore_distributor(
        config: &Self::Config,
        irq_count: usize,
        banks: &[SpiBank<Self::SpiRoutes>],
        control: u32,
        timeout: Tick,
    ) {
        let base = Self::distributor(config);
        // SAFETY: This core has exclusive access to the distributor. The snapshot comes
        // from the same controller.
        unsafe {
            power::restore_distributor::<Self>(
                base,
                irq_count,
                banks,
                control,
                timeout,
                |irq, count, routes| {
                    for (offset, &route) in routes[..count].iter().enumerate() {
                        writeq_relaxed(base + GICD_IROUTER + (irq + offset) * 8, route);
                    }
                },
            );
        }
    }
}

const fn redistributor<C: KernelConfig>(config: &GicV3Config, cpuid: usize) -> usize {
    arch::phys_to_device::<C>(config.redistributors()[cpuid].start)
}

unsafe fn redist_sleep<C: KernelConfig>(
    config: &GicV3Config,
    rd: usize,
    sleep: bool,
    timeout: Tick,
) -> bool {
    // SAFETY: This core has exclusive access to GICR_WAKER. Firmware manages it on systems
    // with two security states.
    unsafe {
        if readl_relaxed(GicV3::<C>::distributor(config)) & GICD_DS == 0 {
            return true;
        }
        let waker = rd + GICR_WAKER;
        let old = readl_relaxed(waker);
        let was_asleep = old & GICR_PROCESSOR_SLEEP != 0;
        let children = if sleep { GICR_CHILDREN_ASLEEP } else { 0 };
        if was_asleep == sleep {
            return old & GICR_CHILDREN_ASLEEP == children
                || common::wait_bits(waker, GICR_CHILDREN_ASLEEP, children, timeout);
        }
        // Wait for completion of the previous state transition before performing a reverse switch.
        if old & GICR_CHILDREN_ASLEEP == children
            && !common::wait_bits(
                waker,
                GICR_CHILDREN_ASLEEP,
                GICR_CHILDREN_ASLEEP ^ children,
                timeout,
            )
        {
            return false;
        }
        writel_relaxed(waker, old ^ GICR_PROCESSOR_SLEEP);
        common::wait_bits(waker, GICR_CHILDREN_ASLEEP, children, timeout)
    }
}

unsafe fn quiesce_cpu_interface(group0: bool) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use core::arch::asm;

            // SAFETY: This core has saved the interface configuration and disabled IRQ.
            unsafe {
                if group0 {
                    asm!("msr icc_igrpen0_el1, xzr", options(nostack));
                }
                asm!("msr icc_igrpen1_el1, xzr", "isb", options(nostack));
            }
        },
        _ => {
            let _ = group0;
            unreachable!()
        },
    }
}

unsafe fn enable_system_registers() {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use core::arch::asm;

            let sre: u64;
            // SAFETY: This core exclusively owns the redistributor and CPU interface.
            unsafe {
                asm!("mrs {}, icc_sre_el1", out(reg) sre, options(nostack));
                asm!("msr icc_sre_el1, {}", "isb", in(reg) sre | 1, options(nostack));
            }
        },
        _ => unreachable!(),
    }
}

unsafe fn restore_cpu_interface(saved: &LocalSnapshot) {
    let LocalSnapshot { control, mask, binary_point, group1_enable, group0_enable, .. } = saved;
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: This core has restored banked interrupt registers, enabling CPU interface.
            unsafe {
                core::arch::asm!("msr icc_ctlr_el1, {:x}", "msr icc_pmr_el1, {:x}", "msr icc_bpr1_el1, {:x}",
                     "isb", "msr icc_igrpen1_el1, {}", "isb", in(reg) *control,
                     in(reg) *mask, in(reg) *binary_point, in(reg) *group1_enable,
                     options(nostack));
                if let Some(enabled) = group0_enable {
                    core::arch::asm!("msr icc_igrpen0_el1, {}", "isb", in(reg) *enabled, options(nostack));
                }
            }
        },
        _ => {
            let _ = (control, mask, binary_point, group1_enable, group0_enable);
            unreachable!()
        },
    }
}

/// Encode this core's Aff3, Aff2, Aff1, RS and target list bit.
const fn sgi_target(affinity: u64) -> u64 {
    ((affinity >> 32) & 255) << 48
        | ((affinity >> 16) & 255) << 32
        | ((affinity >> 8) & 255) << 16
        | ((affinity & 255) >> 4) << 44
        | 1 << (affinity & 15)
}

unsafe fn write_sgi(encoded_sgi: u64) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use core::arch::asm;

            // SAFETY: System register interface is enabled, operands come from the
            // configured IPI capability.
            unsafe { asm!("msr icc_sgi1r_el1, {}", in(reg) encoded_sgi, options(nostack)) };
        },
        _ => {
            let _ = encoded_sgi;
            unreachable!()
        },
    }
}
