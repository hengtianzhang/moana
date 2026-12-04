//! 能力错误的公开类型及返回布局。

use core::mem::size_of;

use moana_std::cap::{
    Cap, CapPath, Error, IpiNumber, IrqControl, LookupError, Result, Untyped,
    irq_control_issue_ipi_signal,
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
fn ipi_issue_rejects_mask_lengths_outside_the_message_limit() {
    let ctl = Cap::<IrqControl>::from(0);
    let untyped = Cap::<Untyped>::from(0);
    let dest = CapPath { root: Cap::from(0), index: 0, depth: 1 };
    let number = IpiNumber::try_from(0).unwrap();
    let max_mask_words = MessageInfo::MAX_MRS - 3;
    let oversized = vec![1; usize::try_from(max_mask_words + 1).unwrap()];
    // SAFETY: 两个掩码均在访问 IPC buffer 前被拒绝。
    unsafe {
        assert_eq!(
            irq_control_issue_ipi_signal(ctl, untyped, number, &[], &dest),
            Err(Error::TruncatedMessage)
        );
        assert_eq!(
            irq_control_issue_ipi_signal(ctl, untyped, number, &oversized, &dest),
            Err(Error::InvalidArgument { index: 3 })
        );
    }
}
