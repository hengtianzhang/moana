//! 能力错误的公开类型及返回布局。

use core::mem::size_of;

use moana_std::cap::{Cap, Error, Firmware, LookupError, Result, firmware_call};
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
fn firmware_call_rejects_lengths_over_the_ipc_limit() {
    let firmware = Cap::<Firmware>::from(0);
    let mut oversized = vec![7; usize::try_from(MessageInfo::MAX_MRS).unwrap() + 1];
    // SAFETY: 切片超出 IPC 消息上限，调用提前返回。
    let result = unsafe { firmware_call(firmware, &mut oversized) };
    assert_eq!(result, Err(Error::RegisterCount));
    assert!(oversized.iter().all(|&word| word == 7));
}
