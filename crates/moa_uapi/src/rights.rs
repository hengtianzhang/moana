// SPDX-License-Identifier: Apache-2.0
//! 能力操作使用的权限掩码。

use moa_bitflags::bitflags;

bitflags! {
    /// 能力权限掩码，占一个 64 位消息字。
    ///
    /// 位 0–3 依次为 Write、Read、Grant、GrantReply，其余位不参与内核的权限判断。
    /// 掩码只限制目标能力原有的权限，不能授予原能力没有的权限；
    /// 各能力类型只解释自身支持的权限位，不提供适用于所有能力的统一访问控制。
    /// 电源管理能力的方法分组见 [`required_right`](crate::PowerControlOp::required_right)。
    /// `from` 保留完整整数，构造和读取此值都不会修改内核能力。
    /// 使用 `contains` 检查权限位，例如 `rights.contains(CapRights::READ)`。
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
    pub struct CapRights: u64 {
        /// 不请求任何可由掩码控制的权限。
        const NONE = 0;
        /// 请求 Write 权限。
        const WRITE = 1;
        /// 请求 Read 权限。
        const READ = 2;
        /// 请求 Grant 权限。
        const GRANT = 4;
        /// 请求 `GrantReply` 权限。
        const GRANT_REPLY = 8;
        /// 请求保留全部四种权限，实际仍受原能力限制。
        const ALL = Self::WRITE.value()
            | Self::READ.value()
            | Self::GRANT.value()
            | Self::GRANT_REPLY.value();
    }
}

impl CapRights {
    /// 检查 Endpoint 权限是否允许建立 Reply 调用链。
    ///
    /// `GRANT` 和 `GRANT_REPLY` 任一置位即可。发起调用仍要求 `WRITE`，
    /// 建立调用链还需要接收方提供 Reply。
    #[inline(always)]
    #[must_use]
    pub const fn allows_reply_chain(self) -> bool {
        self.intersects(Self::GRANT.union(Self::GRANT_REPLY))
    }
}
