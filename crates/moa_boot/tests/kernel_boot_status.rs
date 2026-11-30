//! 校验内核启动状态的协议编码和显示格式。

use moa_boot::KernelBootStatus;

#[test]
fn reserved_status_words_and_error_codes() {
    assert_eq!(KernelBootStatus::from(0), KernelBootStatus::ACK);
    assert_eq!(KernelBootStatus::from(1), KernelBootStatus::INVALID_BOOTINFO_MAGIC);
    assert_eq!(KernelBootStatus::from(u32::MAX), KernelBootStatus::PENDING);
    assert_eq!(KernelBootStatus::ACK.to_string(), "ACK");
    assert_eq!(KernelBootStatus::INVALID_BOOTINFO_MAGIC.to_string(), "invalid BootInfo magic");
    assert_eq!(KernelBootStatus::PENDING.to_string(), "Pending");

    for code in [2, 3, u32::MAX - 1] {
        let status = KernelBootStatus::from(code);
        assert_eq!(status.value(), code);
        assert_eq!(status.to_string(), format!("error {code}"));
    }
}
