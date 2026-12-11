//! QEMU virt 的 PL031 实时时钟。

use moana_std::boot::BootMemoryKind;
use moana_std::cap::{Cap, VmAttributes};
use moana_std::moa::mmio;

use crate::Setup;

const PHYS: u64 = 0x0901_0000;
const DR: usize = 0;
const MR: usize = 0x04;
const CR: usize = 0x0c;
const IMSC: usize = 0x10;
const ICR: usize = 0x1c;

/// 已映射的 PL031 寄存器页。
#[derive(Debug)]
pub struct Pl031 {
    base: usize,
}

impl Pl031 {
    /// QEMU virt 上的 PL031 SPI INTID。
    pub const SPI: u64 = 34;

    /// 将启动信息中授予的 PL031 页映射到根任务。
    ///
    /// # Panics
    /// 启动配置未授予 PL031 页或派生、映射失败时触发。
    ///
    /// # Safety
    /// 调用方须独占 PL031、目标虚拟页和映射所需的启动资源，
    /// 并在使用此对象期间保留设备映射。
    pub unsafe fn map(setup: &mut Setup, base: usize) -> Self {
        let region = setup
            .memory
            .iter()
            .find(|region| {
                region.kind == BootMemoryKind::Device && region.range.start.value() == PHYS
            })
            .expect("PL031 RTC device page");
        // SAFETY: 调用方保留了空闲的目标页，并独占设备 Untyped 和根线程资源。
        unsafe { setup.map_pages(Cap::from(region.slot), base as u64, 1, VmAttributes::DEVICE) };
        Self { base }
    }

    /// 在指定秒数后触发闹钟中断。
    pub fn arm_after(&mut self, seconds: u32) {
        self.disarm();
        // SAFETY: 构造时已映射并独占 PL031 寄存器页。
        unsafe {
            mmio::writel(self.base + CR, 1);
            let now = mmio::readl(self.base + DR);
            mmio::writel(self.base + MR, now.wrapping_add(seconds));
            mmio::writel(self.base + IMSC, 1);
        }
    }

    /// 屏蔽闹钟中断并清除设备端的挂起状态。
    pub fn disarm(&mut self) {
        // SAFETY: 构造时已映射并独占 PL031 寄存器页。
        unsafe {
            mmio::writel(self.base + IMSC, 0);
            mmio::writel(self.base + ICR, 1);
        }
    }
}
