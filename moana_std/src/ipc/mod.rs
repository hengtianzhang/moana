//! IPC buffer access and message transmission.
//!
//! The numbers in each function name count message words passed in registers (MRs).
//! [`call2_1`] sends two MRs and returns the badge, message header, and MR0 from the reply.
//! On receipt, `nr_mrs` in the header gives the total number of words delivered. Only returned MRs
//! within that range are valid.
//! For long messages, pass four MRs in registers and write MR4 onward to the bound [`IpcBuffer`].
//! Use [`ipc_buffer`] to obtain a pointer to this thread's buffer. The transfer functions pass the
//! first MRs directly in registers.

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
