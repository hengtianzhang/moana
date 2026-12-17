// SPDX-License-Identifier: Apache-2.0
//! `CNode` 能力的槽位操作。

use moa_types::repr_enum;

/// 完整能力地址的位宽。
pub const CAP_ADDRESS_BITS: u64 = u64::BITS as u64;

repr_enum! {
    /// [`CNode`](crate::CNode) 能力接受的方法编号。
    ///
    /// 用 [`Syscall::Call`](crate::Syscall::Call) 调用根 `CNode` 能力，
    /// `x0` 为该能力地址，`x1` 的 label 为本枚举值。
    /// 发送调用也可执行这些方法，但无法获得操作结果。
    /// 各方法的原型只描述语义参数，实际按消息字和附带能力传递。
    /// MR0–MR3 位于 `x2`–`x5`，MR4 起位于当前线程 IPC buffer 的同下标 `msg` 槽。
    ///
    /// # 槽位寻址
    ///
    /// `(root, index, depth)` 描述一个能力槽。`root` 先在调用线程的 `CSpace` 中查找，
    /// 再从该 `CNode` 开始解析 `index` 的低 `depth` 位。
    /// 每级先检查 guard，再用槽索引位选择下一槽，直至恰好耗尽指定的位数。
    /// `depth` 使用完整的消息字，允许范围为 1 到 [`CAP_ADDRESS_BITS`](crate::CAP_ADDRESS_BITS)。
    /// 深度为零时返回 `RangeError`。
    /// 不同地址或根能力可能定位到同一个物理槽，槽是否相同以解析结果为准。
    ///
    /// `CNode` 能力本身不使用 [`CapRights`](crate::CapRights) 的四位权限掩码。
    /// 复制时使用 `CapRights::NONE` 不会得到只读 CNode，也不会限制它可寻址的槽。
    ///
    /// # 回复与错误
    ///
    /// 所有方法都通过回复的 `x1` label 返回 [`ErrorCode`](crate::ErrorCode)，`x0` 为零。
    /// 成功回复为 `NoError`，`nr_mrs`、`extra_caps` 和 `caps_unwrapped` 均为零；
    /// 错误详情位于回复 MR 中，不通过回复返回新能力。
    ///
    /// 通用错误为：未知 label 返回 `IllegalOperation`，
    /// 请求缺少消息字或附带能力返回 `TruncatedMessage`，
    /// 深度越界返回 `RangeError`，相对根 `CNode` 的寻址失败返回 `FailedLookup`。
    /// 调用目标或附带能力地址本身查找失败时，遵循系统调用的故障规则。
    /// 多个条件同时无效时，不保证先报告哪一个错误。
    ///
    /// # 执行时间
    ///
    /// 复制、移动和轮换只处理固定数量的槽，寻址耗时仍与 `CNode` 层数有关。
    /// 删除和撤销的耗时随需要清理的能力和对象数量增长，长操作具有抢占检查点；
    /// 取消发送需要遍历目标 Endpoint 的发送队列。
    /// 这些调用都不承诺固定的完成时间。
    pub enum CNodeOp: u64, start = 1, step = 1 {
        /// 派生一份能力到目标空槽，并按掩码限制权限。
        ///
        /// ```text
        /// pub fn cnode_copy(dest_root: Cap<CNode>, dest_index: u64, dest_depth: u64,
        ///     src_root: Cap<CNode>, src_index: u64, src_depth: u64,
        ///     rights: CapRights) -> ErrorCode;
        /// ```
        ///
        /// `dest_root` 为调用目标，请求消息头为 `MessageInfo::with_caps(1, 1, 5)`。
        ///
        /// | 参数 | 传递位置 |
        /// | --- | --- |
        /// | `dest_index`、`dest_depth` | MR0、MR1 |
        /// | `src_index`、`src_depth` | MR2、MR3 |
        /// | `rights` | MR4，`msg[4]` |
        /// | `src_root` | `caps_or_badges[0]` |
        ///
        /// 成功时源槽保持不变，目标槽得到派生能力；不复制底层内核对象。
        /// badge 和 `CNode` guard 保持原值，权限只能按源能力类型的规则保留或降低。
        /// 派生是否允许以及其他元数据如何处理，由源能力类型决定。
        ///
        /// 源槽必须非空，目标槽必须为空，二者因此不能是同一个槽。
        /// 除通用错误外，源槽为空返回 `FailedLookup`，目标非空返回 `DeleteFirst`；
        /// 能力不可派生返回 `IllegalOperation`，Untyped 仍有派生后代时返回 `RevokeFirst`。
        Copy,
        /// 派生并减权，同时设置新能力的附加数据。
        ///
        /// ```text
        /// pub fn cnode_mint(dest_root: Cap<CNode>, dest_index: u64, dest_depth: u64,
        ///     src_root: Cap<CNode>, src_index: u64, src_depth: u64, rights: CapRights,
        ///     data: CapData) -> ErrorCode;
        /// ```
        ///
        /// `dest_root` 为调用目标，请求消息头为 `MessageInfo::with_caps(2, 1, 6)`。
        ///
        /// | 参数 | 传递位置 |
        /// | --- | --- |
        /// | `dest_index`、`dest_depth` | MR0、MR1 |
        /// | `src_index`、`src_depth` | MR2、MR3 |
        /// | `rights`、`data` | MR4、MR5，`msg[4]`、`msg[5]` |
        /// | `src_root` | `caps_or_badges[0]` |
        ///
        /// 成功时保留源能力，目标槽得到按 `rights` 减权并应用 `data` 的派生能力。
        /// Endpoint 和 Notification 要求源 badge 为零，新 badge 取 `data` 的完整值。
        /// `CNode` 按 [`CapData::cnode`](crate::CapData::cnode) 的格式设置 guard，
        /// `guard_size` 加槽索引位数不得超过 64。其他能力按自身规则解释或忽略附加数据。
        ///
        /// 槽位要求和派生错误同 [`Copy`](CNodeOp::Copy)。
        /// 非零源 badge、无效 `CNode` guard 或该能力不支持的数据更新返回 `IllegalOperation`。
        Mint,
        /// 把源能力移入目标空槽。
        ///
        /// ```text
        /// pub fn cnode_move(dest_root: Cap<CNode>, dest_index: u64, dest_depth: u64,
        ///     src_root: Cap<CNode>, src_index: u64, src_depth: u64) -> ErrorCode;
        /// ```
        ///
        /// `dest_root` 为调用目标，请求消息头为 `MessageInfo::with_caps(3, 1, 4)`。
        ///
        /// | 参数 | 传递位置 |
        /// | --- | --- |
        /// | `dest_index`、`dest_depth` | MR0、MR1 |
        /// | `src_index`、`src_depth` | MR2、MR3 |
        /// | `src_root` | `caps_or_badges[0]` |
        ///
        /// 成功后源槽为空，目标槽保存原能力，权限、附加数据和派生关系保持不变。
        /// 此操作不派生能力，因此不要求源能力满足复制条件。
        ///
        /// 除通用错误外，源槽为空返回 `FailedLookup`，目标非空返回 `DeleteFirst`。
        /// 非空源槽与目标槽相同时也返回 `DeleteFirst`，不作为空操作成功。
        Move,
        /// 移动能力，同时更新附加数据。
        ///
        /// ```text
        /// pub fn cnode_mutate(dest_root: Cap<CNode>, dest_index: u64, dest_depth: u64,
        ///     src_root: Cap<CNode>, src_index: u64, src_depth: u64, data: CapData) -> ErrorCode;
        /// ```
        ///
        /// `dest_root` 为调用目标，请求消息头为 `MessageInfo::with_caps(4, 1, 5)`。
        ///
        /// | 参数 | 传递位置 |
        /// | --- | --- |
        /// | `dest_index`、`dest_depth` | MR0、MR1 |
        /// | `src_index`、`src_depth` | MR2、MR3 |
        /// | `data` | MR4，`msg[4]` |
        /// | `src_root` | `caps_or_badges[0]` |
        ///
        /// 槽位要求和移动结果同 [`Move`](CNodeOp::Move)，不会改变权限或建立派生关系。
        /// `CNode` 可以更新 guard。Endpoint、Notification 和 `PowerControl` 不允许此操作，
        /// 即使新数据等于旧 badge 也不允许。其他能力按自身规则处理附加数据。
        ///
        /// 除移动的错误外，数据更新不被该类型接受或 `CNode` guard 无效时返回 `IllegalOperation`。
        Mutate,
        /// 将中间槽移到目标槽，再将源槽移到中间槽。
        ///
        /// ```text
        /// pub fn cnode_rotate(dest_root: Cap<CNode>, dest_index: u64, dest_depth: u64,
        ///     pivot_data: CapData, pivot_root: Cap<CNode>, pivot_index: u64, pivot_depth: u64,
        ///     src_data: CapData, src_root: Cap<CNode>, src_index: u64,
        ///     src_depth: u64) -> ErrorCode;
        /// ```
        ///
        /// `dest_root` 为调用目标，请求消息头为 `MessageInfo::with_caps(5, 2, 8)`。
        ///
        /// | 参数 | 传递位置 |
        /// | --- | --- |
        /// | `dest_index`、`dest_depth` | MR0、MR1 |
        /// | `pivot_data`、`pivot_index` | MR2、MR3 |
        /// | `pivot_depth` | MR4，`msg[4]` |
        /// | `src_data` | MR5，`msg[5]` |
        /// | `src_index`、`src_depth` | MR6、MR7，`msg[6]`、`msg[7]` |
        /// | `pivot_root`、`src_root` | `caps_or_badges[0]`、`caps_or_badges[1]` |
        ///
        /// 源槽和中间槽必须非空，中间槽必须与另两个槽不同。
        /// 目标槽与源槽不同时，目标槽必须为空，成功后源槽被清空；
        /// 目标槽与源槽相同时，交换源槽和中间槽的两份能力。
        /// 所有校验通过后一次完成变更，不暴露只完成一半轮换的状态。
        ///
        /// `pivot_data` 应用于原中间槽能力，随它进入目标槽；
        /// `src_data` 应用于原源槽能力，随它进入中间槽。
        /// 两次数据更新均遵循 [`Mutate`](CNodeOp::Mutate) 的规则，不改变权限和派生关系。
        ///
        /// 除通用错误外，源槽或中间槽为空返回 `FailedLookup`，
        /// 独立目标槽非空返回 `DeleteFirst`；中间槽与任一其他槽相同，
        /// 或任一能力不接受数据更新时返回 `IllegalOperation`。
        Rotate,
        /// 删除一个能力并清空其槽。
        ///
        /// ```text
        /// pub fn cnode_delete(slot_root: Cap<CNode>, slot_index: u64,
        ///     slot_depth: u64) -> ErrorCode;
        /// ```
        ///
        /// `slot_root` 为调用目标，请求消息头为 `MessageInfo::new(6, 2)`。
        /// `slot_index`、`slot_depth` 分别位于 MR0、MR1，不传附带能力。
        ///
        /// 可寻址的空槽也成功。删除的是这一份能力，不按派生关系撤销其他副本。
        /// 能力关联状态按对象类型清理；删除最后一份对象能力时，还会触发对象的销毁处理。
        /// 销毁 TCB 或 `CNode` 可能继续删除它持有的能力，形成较长的清理过程。
        ///
        /// 删除根 `CNode` 不保证递归回收整个 CSpace，可能留下不可达的子 `CNode`。
        /// 完整回收应由用户从叶向根安排删除，或撤销覆盖这些对象的 Untyped。
        /// 若清理过程销毁当前线程，调用不会返回。
        ///
        /// 仅产生通用错误；成功返回时目标槽已清空，清理过程可以被抢占。
        Delete,
        /// 删除目标能力的可撤销派生后代。
        ///
        /// ```text
        /// pub fn cnode_revoke(slot_root: Cap<CNode>, slot_index: u64,
        ///     slot_depth: u64) -> ErrorCode;
        /// ```
        ///
        /// `slot_root` 为调用目标，请求消息头为 `MessageInfo::new(7, 2)`。
        /// `slot_index`、`slot_depth` 分别位于 MR0、MR1，不传附带能力。
        ///
        /// 按内核记录的派生关系删除后代，保留目标能力本身；空槽或没有后代时也成功。
        /// 撤销范围可以跨越多个 CSpace，但不等于所有指向同一对象的能力。
        /// 例如从派生副本继续复制可能形成同级副本，不能据此假定它们都是该副本的后代。
        /// 删除后代时触发的对象清理规则同 [`Delete`](CNodeOp::Delete)。
        ///
        /// 仅产生通用错误，遍历和删除过程可以被抢占，不提供整批回滚。
        /// 若操作中销毁当前线程，调用不会返回；若目标能力所在存储被一并销毁，
        /// 撤销也可能提前结束。用户应保证执行线程和目标能力的存储不落入销毁范围。
        Revoke,
        /// 取消指定 Endpoint 与 badge 上尚未交付的发送。
        ///
        /// ```text
        /// pub fn cnode_cancel_badged_sends(slot_root: Cap<CNode>, slot_index: u64,
        ///     slot_depth: u64) -> ErrorCode;
        /// ```
        ///
        /// `slot_root` 为调用目标，请求消息头为 `MessageInfo::new(8, 2)`。
        /// `slot_index`、`slot_depth` 分别位于 MR0、MR1，不传附带能力。
        ///
        /// 指定槽必须持有 Endpoint 能力，且同时具备 Read、Write、Grant 和 `GrantReply`。
        /// badge 从该能力读取，不作为参数另传。badge 为零时不做取消，仍成功返回。
        /// badge 非零时，从该 Endpoint 的发送队列移除所有 badge 相等的等待者，
        /// 包括尚未交付的 Call；不会取消已经交付后正在等待回复的调用。
        /// 被取消的普通发送者恢复为可调度状态，故障发送者按故障状态处理。
        /// 此操作保留能力和 badge，不返回取消数量，也不向发送者返回取消错误码。
        ///
        /// 除通用错误外，槽为空、不是 Endpoint 或缺少上述任一权限时返回 `IllegalOperation`。
        CancelBadgedSends,
    }
}
