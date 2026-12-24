//! Wake a suspended core with the QEMU PL031 timer interrupt.

use core::fmt::Arguments;

use moana_std::boot::InitialCap;
use moana_std::cap::{self, Cap, CapRights, Error, ObjectType, SuspendMode};
use moana_std::moa::sizes::Sizes;
use moana_std::sched;

use crate::{Pl031, Setup, counter, millis, tick_rate};

const BASE: usize = usize::SZ_16M;
const BADGE: u64 = 0x08;

/// Request a specified depth. Return `true` when the RTC notifies successful delivery.
///
/// # Panics
///
/// Triggered when RTC is not granted or wake-up check fails.
///
/// # Safety
///
/// The caller must exclusively access RTC, its SPI, startup resources, and the root thread IPC
/// buffer.
/// The caller must retain the virtual page mapped to RTC and keep all other devices idle.
pub unsafe fn suspend_with_rtc(
    mode: SuspendMode,
    setup: &mut Setup,
    log: impl Fn(&Arguments<'_>),
    flush: impl FnOnce(),
) -> bool {
    // SAFETY: Caller exclusively accesses RTC, SPI, and the required root thread resources.
    let outcome = unsafe {
        run(mode, setup, || {
            log(&format_args!("CPU0: Request {mode:?} suspend with a PL031 alarm set for 2 s"));
            flush();
        })
    };
    match outcome {
        Ok((elapsed, pending)) => {
            log(&format_args!("  CPU0 resumed after {elapsed} ns"));
            log(&format_args!("  Alarm notification badge {BADGE:#x}: {pending}"));
            true
        },
        Err(Error::IllegalOperation) => {
            log(&format_args!("{mode:?} suspend unavailable in this board/firmware configuration"));
            false
        },
        Err(error) => panic!("suspend with RTC: {error}"),
    }
}

unsafe fn run(
    mode: SuspendMode,
    setup: &mut Setup,
    ready: impl FnOnce(),
) -> Result<(u64, &'static str), Error> {
    // SAFETY: The idle thread exclusively owns the RTC and its IRQ. The RTC alarm is the only
    // configured wake-up source.
    unsafe {
        let mut rtc = Pl031::map(setup, BASE);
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
        // Bind RTC notifications to the root thread so that when the CPU is woken by an alarm, the
        // notification can be delivered.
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
