// SPDX-License-Identifier: Apache-2.0
//! 加载器早期串口接口。

/// 加载器早期串口的轮询输出接口。
pub trait EarlySerial: Sync {
    /// 初始化设备并保存寄存器虚拟基址。
    /// 此步骤在 Rust panic 输出可用前运行，满足启动前提时实现须正常返回。
    ///
    /// # Safety
    /// 须在启动主核进入 Rust 后调用。设备须已建立有效的 Device 映射，
    /// 电源、复位、时钟和引脚须就绪。调用期间须独占设备。
    unsafe fn init(&self);

    /// 向串口写入字节。
    ///
    /// # Safety
    /// 初始化须已完成并对调用核可见。调用期间须保持 Device 映射有效，并独占设备。
    unsafe fn write_bytes(&self, bytes: &[u8]);
}
