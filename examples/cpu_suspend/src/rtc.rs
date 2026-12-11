//! 用 QEMU PL031 的闹钟中断唤醒有相应 PSCI 状态的板型。

use moana_std::boot::{BootMemoryKind, InitialCap};
use moana_std::cap::{self, Cap, CapRights, Error, ObjectType, SuspendMode, VmAttributes};
use moana_std::moa::mmio;
use moana_std::moa::sizes::Sizes;
use moana_std::sched;
use qsupport::{Setup, boot_info, counter, millis, tick_rate};

const RTC_PHYS: u64 = 0x0901_0000;
const RTC_SPI: u64 = 34;
const BASE: usize = usize::SZ_32M;
const DR: usize = 0;
const MR: usize = 0x04;
const CR: usize = 0x0c;
const IMSC: usize = 0x10;
const ICR: usize = 0x1c;
const BADGE: u64 = 0x08;

/// 使用本核的 `PowerControl` 请求指定深度，并从原入口继续执行。
///
/// # Panics
/// 示例未以单核启动、未获授 RTC 或唤醒检查失败时触发。
pub fn suspend_with_rtc(mode: SuspendMode) {
    // SAFETY: 本例的单核启动配置独占 RTC 和 SPI，其余设备保持空闲。
    let outcome = unsafe { run(mode) };
    match outcome {
        Ok((elapsed, pending)) => {
            qruntime::println!("{mode:?} suspend returned to the caller after {elapsed} ns");
            qruntime::println!("  RTC notification {BADGE:#x} ({pending})");
        },
        Err(Error::IllegalOperation) => {
            qruntime::println!("{mode:?} suspend unavailable in this board/firmware configuration");
        },
        Err(error) => panic!("suspend with RTC: {error}"),
    }
}

unsafe fn run(mode: SuspendMode) -> Result<(u64, &'static str), Error> {
    // SAFETY: 根线程独占 RTC 和它的 IRQ，只有 RTC 闹钟被配置为唤醒源。
    unsafe {
        let mut setup = Setup::new(boot_info(), qruntime::first_free_slot());
        assert_eq!(setup.info.cpu_count, 1, "RTC suspend example requires one online CPU");
        let region = setup
            .memory
            .iter()
            .find(|region| {
                region.kind == BootMemoryKind::Device && region.range.start.value() == RTC_PHYS
            })
            .expect("PL031 RTC device page");
        let slot = setup.slots(1);
        cap::untyped_retype(Cap::from(region.slot), ObjectType::Page4K, 0, &setup.root, slot, 1, 0)
            .expect("retype RTC page");
        setup.map(
            Cap::from(slot),
            Setup::vspace(),
            BASE as u64,
            CapRights::READ | CapRights::WRITE,
            VmAttributes::DEVICE,
        );
        let handler = setup.object(ObjectType::IrqHandler, 0);
        let notification = setup.object(ObjectType::Notification, 0);
        let signal = setup.badge(notification, CapRights::WRITE, BADGE);
        let root = Cap::from(InitialCap::RootTcb.value());
        cap::irq_control_configure_handler(
            Cap::from(InitialCap::IrqControl.value()),
            handler,
            RTC_SPI,
        )
        .expect("claim RTC SPI");
        cap::irq_handler_set_notification(handler, signal).expect("bind wake notification");
        cap::tcb_bind_notification(root, notification).expect("bind root wake notification");
        cap::irq_handler_ack(handler).expect("enable RTC IRQ");
        let power = Cap::from(InitialCap::PowerControl.value());
        qruntime::println!("CPU0 requests {mode:?} suspend with a PL031 alarm");
        qruntime::flush();

        mmio::writel(BASE + IMSC, 0);
        mmio::writel(BASE + ICR, 1);
        mmio::writel(BASE + CR, 1);
        let seconds = mmio::readl(BASE + DR);
        mmio::writel(BASE + MR, seconds.wrapping_add(2));
        mmio::writel(BASE + IMSC, 1);

        let rate = tick_rate();
        let before = counter();
        let limit = before + rate.nanos_to_ticks_ceil(millis(3000)).unwrap();
        let res = loop {
            let res = cap::suspend(power, mode);
            if res == Err(Error::ResourceBusy) && counter() < limit {
                sched::yield_budget();
            } else {
                break res;
            }
        };
        let elapsed = rate.saturating_ticks_to_nanos_floor(counter() - before).value();
        let outcome = res.map(|()| {
            let badge = cap::try_wait(notification).value();
            if badge == 0 {
                assert_eq!(cap::wait(notification).value(), BADGE);
                (elapsed, "arrived after the suspend call returned")
            } else {
                assert_eq!(badge, BADGE);
                (elapsed, "pending when the suspend call returned")
            }
        });
        mmio::writel(BASE + IMSC, 0);
        mmio::writel(BASE + ICR, 1);
        cap::irq_handler_clear(handler).expect("clear RTC IRQ");
        cap::tcb_unbind_notification(root).expect("unbind wake notification");
        outcome
    }
}
