//! IPC buffer 访问与消息传输。
//!
//! 函数名中的数字表示寄存器消息字（MR）数量。
//! [`call2_1`] 发送两个寄存器 MR，保留回复的 MR0，并返回 badge 和消息头。
//! 接收时，消息头的 `nr_mrs` 记录实际交付的消息字总数，返回的 MR 只在该范围内有效。
//! 发送长消息时传入四个寄存器 MR，并在已绑定的 [`IpcBuffer`] 中填好 MR4 起的消息字。
//! 用 [`ipc_buffer`] 取得本线程的缓冲区指针，传输函数直接传递寄存器 MR。

mod buffer;
mod transfer;

pub use buffer::{IpcBuffer, ipc_buffer, set_ipc_buffer};
pub use moa_uapi::{Badge, Endpoint, MessageInfo, Reply, Waitable};
pub use transfer::{
    call0_0, call0_1, call0_2, call0_3, call0_4, call1_0, call1_1, call1_2, call1_3, call1_4,
    call2_0, call2_1, call2_2, call2_3, call2_4, call3_0, call3_1, call3_2, call3_3, call3_4,
    call4_0, call4_1, call4_2, call4_3, call4_4, recv_call0, recv_call1, recv_call2, recv_call3,
    recv_call4, recv0, recv1, recv2, recv3, recv4, reply0, reply0_recv_call0, reply0_recv_call1,
    reply0_recv_call2, reply0_recv_call3, reply0_recv_call4, reply1, reply1_recv_call0,
    reply1_recv_call1, reply1_recv_call2, reply1_recv_call3, reply1_recv_call4, reply2,
    reply2_recv_call0, reply2_recv_call1, reply2_recv_call2, reply2_recv_call3, reply2_recv_call4,
    reply3, reply3_recv_call0, reply3_recv_call1, reply3_recv_call2, reply3_recv_call3,
    reply3_recv_call4, reply4, reply4_recv_call0, reply4_recv_call1, reply4_recv_call2,
    reply4_recv_call3, reply4_recv_call4, send0, send1, send2, send3, send4, try_recv_call0,
    try_recv_call1, try_recv_call2, try_recv_call3, try_recv_call4, try_recv0, try_recv1,
    try_recv2, try_recv3, try_recv4, try_send0, try_send0_recv_call0, try_send0_recv_call1,
    try_send0_recv_call2, try_send0_recv_call3, try_send0_recv_call4, try_send0_recv0,
    try_send0_recv1, try_send0_recv2, try_send0_recv3, try_send0_recv4, try_send1,
    try_send1_recv_call0, try_send1_recv_call1, try_send1_recv_call2, try_send1_recv_call3,
    try_send1_recv_call4, try_send1_recv0, try_send1_recv1, try_send1_recv2, try_send1_recv3,
    try_send1_recv4, try_send2, try_send2_recv_call0, try_send2_recv_call1, try_send2_recv_call2,
    try_send2_recv_call3, try_send2_recv_call4, try_send2_recv0, try_send2_recv1, try_send2_recv2,
    try_send2_recv3, try_send2_recv4, try_send3, try_send3_recv_call0, try_send3_recv_call1,
    try_send3_recv_call2, try_send3_recv_call3, try_send3_recv_call4, try_send3_recv0,
    try_send3_recv1, try_send3_recv2, try_send3_recv3, try_send3_recv4, try_send4,
    try_send4_recv_call0, try_send4_recv_call1, try_send4_recv_call2, try_send4_recv_call3,
    try_send4_recv_call4, try_send4_recv0, try_send4_recv1, try_send4_recv2, try_send4_recv3,
    try_send4_recv4,
};
