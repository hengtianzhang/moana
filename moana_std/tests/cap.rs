//! Incorrect exposure of capability types and return layout.

use core::mem::size_of;

use moana_std::cap::{
    Cap, Error, IpiNumber, IpiSignal, IrqControl, LookupError, Result,
    irq_control_configure_ipi_signal,
};
use moana_std::ipc::MessageInfo;

#[test]
fn typed_error_result_preserves_details() {
    let result: Result<()> = Err(Error::NotEnoughMemory { remaining: 4096 });
    assert!(matches!(result, Err(Error::NotEnoughMemory { remaining: 4096 })));
}

#[test]
fn lookup_details_keep_the_error_within_three_words() {
    assert!(size_of::<LookupError>() <= 2 * size_of::<u64>());
    assert!(size_of::<Error>() <= 3 * size_of::<u64>());
    assert!(size_of::<Result<()>>() <= 3 * size_of::<u64>());
    assert!(size_of::<Result<u64>>() <= 3 * size_of::<u64>());
}

#[test]
fn ipi_configure_rejects_mask_lengths_outside_the_message_limit() {
    let ctl = Cap::<IrqControl>::from(0);
    let signal = Cap::<IpiSignal>::from(0);
    let number = IpiNumber::try_from(0).unwrap();
    let max_mask_words = MessageInfo::MAX_MRS - 1;
    let oversized = vec![1; usize::try_from(max_mask_words + 1).unwrap()];
    // SAFETY: Both masks are rejected prior to accessing the IPC buffer.
    unsafe {
        assert_eq!(
            irq_control_configure_ipi_signal(ctl, signal, number, &[]),
            Err(Error::TruncatedMessage)
        );
        assert_eq!(
            irq_control_configure_ipi_signal(ctl, signal, number, &oversized),
            Err(Error::InvalidArgument { index: 1 })
        );
    }
}
