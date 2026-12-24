//! Check the wire encoding and display format of kernel boot status.

use moa_boot::KernelBootStatus;

#[test]
fn reserved_status_words_and_error_codes() {
    assert_eq!(KernelBootStatus::from(0), KernelBootStatus::ACK);
    assert_eq!(KernelBootStatus::from(1), KernelBootStatus::INVALID_BOOTINFO_MAGIC);
    assert_eq!(KernelBootStatus::from(2), KernelBootStatus::INVALID_BOOTINFO_LAYOUT);
    assert_eq!(KernelBootStatus::from(3), KernelBootStatus::COUNTER_FREQUENCY_MISMATCH);
    assert_eq!(KernelBootStatus::from(4), KernelBootStatus::UNSUPPORTED_PSCI_VERSION);
    assert_eq!(KernelBootStatus::from(5), KernelBootStatus::INVALID_SUSPEND_STATE);
    assert_eq!(KernelBootStatus::from(6), KernelBootStatus::CPU_CAP_MISMATCH);
    assert_eq!(KernelBootStatus::from(7), KernelBootStatus::INVALID_DOMAIN_COUNT);
    assert_eq!(KernelBootStatus::from(8), KernelBootStatus::INVALID_IRQ_CONFIG);
    assert_eq!(KernelBootStatus::from(9), KernelBootStatus::MEMBLOCK_FAILED);
    assert_eq!(KernelBootStatus::from(u32::MAX - 1), KernelBootStatus::RELEASED);
    assert_eq!(KernelBootStatus::from(u32::MAX), KernelBootStatus::PENDING);
    assert_eq!(KernelBootStatus::ACK.to_string(), "ACK");
    assert_eq!(KernelBootStatus::INVALID_BOOTINFO_MAGIC.to_string(), "invalid BootInfo magic");
    assert_eq!(KernelBootStatus::INVALID_BOOTINFO_LAYOUT.to_string(), "invalid BootInfo layout");
    assert_eq!(
        KernelBootStatus::COUNTER_FREQUENCY_MISMATCH.to_string(),
        "counter frequency mismatch"
    );
    assert_eq!(KernelBootStatus::UNSUPPORTED_PSCI_VERSION.to_string(), "unsupported PSCI version");
    assert_eq!(KernelBootStatus::INVALID_SUSPEND_STATE.to_string(), "invalid suspend state");
    assert_eq!(KernelBootStatus::CPU_CAP_MISMATCH.to_string(), "CPU capability mismatch");
    assert_eq!(
        KernelBootStatus::INVALID_DOMAIN_COUNT.to_string(),
        "invalid scheduling domain count"
    );
    assert_eq!(KernelBootStatus::INVALID_IRQ_CONFIG.to_string(), "invalid interrupt configuration");
    assert_eq!(KernelBootStatus::MEMBLOCK_FAILED.to_string(), "boot memory setup failed");
    assert_eq!(KernelBootStatus::RELEASED.to_string(), "Released");
    assert_eq!(KernelBootStatus::PENDING.to_string(), "Pending");

    for code in [10, u32::MAX - 2] {
        let status = KernelBootStatus::from(code);
        assert_eq!(status.value(), code);
        assert_eq!(status.to_string(), format!("error {code}"));
    }
}
