// SPDX-License-Identifier: Apache-2.0
//! 电源管理能力的方法和返回状态。

use moa_types::repr_enum;

use crate::CapRights;

repr_enum! {
    /// [`PowerManage`](crate::PowerManage) 能力接受的方法编号。
    /// 原型描述对象方法的语义参数，请求 label 为方法编号，附带能力数为零。
    /// 使用 [`Call`](crate::Syscall::Call) 时，`cap` 位于 `x0`，
    /// 回复 label 为 [`ErrorCode`](crate::ErrorCode)。
    ///
    /// 每个根任务持有全部四组权限，可通过 CNode Copy 或 Mint 派生所需的子集。
    /// 调用所需的权限由 [`Self::required_right`] 给出，权限不足时返回 `IllegalOperation`。
    pub enum PowerManageOp: u64, start = 1, step = 1 {
        /// 以 `WRITE` 权限请求本核进入保留上下文的 standby。
        ///
        /// `pub fn suspend_light(cap: Cap<PowerManage>) -> ErrorCode;`
        ///
        /// 标准库通过 `suspend(cap, SuspendMode::Light)` 发起调用。
        /// 请求为 `MessageInfo::new(1, 0, 0, 0)`，成功回复不含 MR。
        SuspendLight,
        /// 以 `GRANT` 权限在其他核都下线后请求板型指定的 powerdown。
        ///
        /// `pub fn suspend_deep(cap: Cap<PowerManage>) -> ErrorCode;`
        ///
        /// 标准库通过 `suspend(cap, SuspendMode::Deep)` 发起调用。
        /// 请求为 `MessageInfo::new(2, 0, 0, 0)`，成功回复不含 MR。
        SuspendDeep,
        /// 以 `WRITE` 权限下线本核，重新上线并恢复原线程后返回。
        /// 查询时若其余核均未在线，返回 `ResourceBusy`。下线顺序由应用协调。
        ///
        /// `pub fn offline(cap: Cap<PowerManage>) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(3, 0, 0, 0)`，成功回复不含 MR。
        Offline,
        /// 以 `READ` 权限查询目标核的电源状态。
        ///
        /// `pub fn cpu_state(cap: Cap<PowerManage>, cpu: u64) -> (ErrorCode, CpuState);`
        ///
        /// 请求为 `MessageInfo::new(4, 0, 0, 1)`，MR0 为逻辑核号 `cpu`。
        /// 成功回复含一个 MR，MR0 为 [`CpuState`] 的编码值。
        CpuState,
        /// 以 `GRANT` 权限请求恢复已下线的核。
        ///
        /// `pub fn online(cap: Cap<PowerManage>, cpu: u64) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(5, 0, 0, 1)`，MR0 为逻辑核号 `cpu`。
        /// 固件接受启动请求后返回成功，回复不含 MR。
        Online,
        /// 以 `GRANT_REPLY` 权限关闭整机。
        ///
        /// `pub fn system_off(cap: Cap<PowerManage>) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(6, 0, 0, 0)`。成功关机时不返回，失败时回复错误码。
        SystemOff,
        /// 以 `GRANT_REPLY` 权限复位整机。
        ///
        /// `pub fn system_reset(cap: Cap<PowerManage>) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(7, 0, 0, 0)`。成功复位时不返回，失败时回复错误码。
        SystemReset,
    }
}

impl PowerManageOp {
    /// 调用本方法所需的电源管理权限位。
    pub const fn required_right(self) -> CapRights {
        match self {
            Self::CpuState => CapRights::READ,
            Self::SuspendLight | Self::Offline => CapRights::WRITE,
            Self::SuspendDeep | Self::Online => CapRights::GRANT,
            Self::SystemOff | Self::SystemReset => CapRights::GRANT_REPLY,
        }
    }
}

repr_enum! {
    /// PSCI `AFFINITY_INFO` 在 affinity level 0 返回的处理器电源状态。
    pub enum CpuState: u64, start = 0, step = 1 {
        /// 固件报告 ON，包含可由中断唤醒的待机状态。
        Online,
        /// 固件报告 OFF。
        Off,
        /// 固件已接受 CPU_ON，目标核正在上电。
        Starting,
    }
}
