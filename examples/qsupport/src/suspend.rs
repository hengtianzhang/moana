//! 用 QEMU PL031 的闹钟中断唤醒有相应 PSCI 状态的板型。

use core::fmt::Arguments;

use moana_std::boot::InitialCap;
use moana_std::cap::{self, Cap, CapRights, Error, ObjectType, SuspendMode};
use moana_std::moa::sizes::Sizes;
use moana_std::sched;

use crate::{Pl031, Setup, boot_info, counter, millis, tick_rate};

const BASE: usize = usize::SZ_32M;
const BADGE: u64 = 0x08;

/// 使用本核的 `PowerControl` 请求指定深度，并从原入口继续执行。
///
/// # Panics
/// 示例未以单核启动、未获授 RTC 或唤醒检查失败时触发。
///
/// # Safety
/// 调用方须独占 RTC、其 SPI、由 `first_free_slot` 起的空槽和根线程 IPC buffer。
/// 调用方须保留 RTC 映射使用的虚拟页，并保持其余设备空闲。
pub unsafe fn suspend_with_rtc(
    mode: SuspendMode,
    first_free_slot: u64,
    log: impl Fn(&Arguments<'_>),
    flush: impl FnOnce(),
) {
    // SAFETY: 调用者独占 RTC、SPI 和所需的根线程资源。
    let outcome = unsafe {
        run(mode, first_free_slot, || {
            log(&format_args!("CPU0 requests {mode:?} suspend; wake source: PL031 alarm (+2 s)"));
            flush();
        })
    };
    match outcome {
        Ok((elapsed, pending)) => {
            log(&format_args!("{mode:?} suspend returned to the caller after {elapsed} ns"));
            log(&format_args!("  RTC notification {BADGE:#x} ({pending})"));
        },
        Err(Error::IllegalOperation) => {
            log(&format_args!("{mode:?} suspend unavailable in this board/firmware configuration"));
        },
        Err(error) => panic!("suspend with RTC: {error}"),
    }
}

unsafe fn run(
    mode: SuspendMode,
    first_free_slot: u64,
    ready: impl FnOnce(),
) -> Result<(u64, &'static str), Error> {
    // SAFETY: 根线程独占 RTC 和它的 IRQ，只有 RTC 闹钟被配置为唤醒源。
    unsafe {
        let mut setup = Setup::new(boot_info(), first_free_slot);
        assert_eq!(setup.info.cpu_count, 1, "RTC suspend example requires one online CPU");
        let mut rtc = Pl031::map(&mut setup, BASE);
        let handler = setup.object(ObjectType::IrqHandler, 0);
        let notification = setup.object(ObjectType::Notification, 0);
        let signal = setup.badge(notification, CapRights::WRITE, BADGE);
        let root = Cap::from(InitialCap::RootTcb.value());
        cap::irq_control_configure_handler(
            Cap::from(InitialCap::IrqControl.value()),
            handler,
            Pl031::SPI,
        )
        .expect("claim RTC SPI");
        cap::irq_handler_set_notification(handler, signal).expect("bind wake notification");
        // 把 RTC 通知绑定到根线程，让闹钟唤醒 CPU 后可以交付通知。
        cap::tcb_bind_notification(root, notification).expect("bind root wake notification");
        cap::irq_handler_ack(handler).expect("enable RTC IRQ");
        let power = Cap::from(InitialCap::PowerControl.value());
        ready();
        rtc.arm_after(2);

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
        rtc.disarm();
        cap::irq_handler_clear(handler).expect("clear RTC IRQ");
        cap::tcb_unbind_notification(root).expect("unbind wake notification");
        outcome
    }
}
