//! IPC 对端标识与通知位集合。

use moa_types::newtype;

newtype! {
    /// 接收时由内核写入的 64 位标识。
    ///
    /// endpoint 消息返回发送方所用能力的 badge；notification 返回累积的 badge 按位或。
    /// 能力上的 badge 由能力操作设置，构造本值不会创建或改变内核能力的 badge。
    /// 零也是合法值，不能普遍用作非阻塞接收失败的唯一判据。
    pub struct Badge(u64);
}
