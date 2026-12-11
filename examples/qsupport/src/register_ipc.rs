//! 在示例中按消息长度选择相应的寄存器 IPC 接口。

use moana_std::ipc::{Badge, MessageInfo};

/// 从寄存器收取的消息前缀。
#[derive(Debug)]
pub struct Packet {
    /// 发送能力的 badge。
    pub badge: Badge,
    /// 内核返回的消息头。
    pub info: MessageInfo,
    /// 所选接收函数返回的几个寄存器值，其余元素仅用于填充。
    pub words: [u64; 4],
}

impl Packet {
    /// 构造从寄存器拿到的消息前缀。
    pub const fn new(badge: Badge, info: MessageInfo, words: [u64; 4]) -> Self {
        Self { badge, info, words }
    }

    /// 核对完整的消息长度和调用者保留的前缀。
    ///
    /// # Panics
    /// 收到的消息与约定不同时触发。
    pub fn check(&self, badge: u64, label: u64, words: &[u64], kept: usize) {
        assert_eq!(self.badge.value(), badge);
        assert_eq!(self.info, MessageInfo::new(label, words.len() as u64));
        let visible = kept.min(words.len());
        assert_eq!(&self.words[..visible], &words[..visible]);
    }
}

/// 根据 0–4 字的发送长度选择相应的发送或回复函数。
#[macro_export]
macro_rules! send_registers {
    ($name:ident, $count:expr, [$($arg:expr),+], $words:expr) => {{
        use ::moana_std::ipc;
        match $count {
            0 => ipc::${concat($name, "0")}($($arg),+),
            1 => ipc::${concat($name, "1")}($($arg),+, $words[0]),
            2 => ipc::${concat($name, "2")}($($arg),+, $words[0], $words[1]),
            3 => ipc::${concat($name, "3")}($($arg),+, $words[0], $words[1], $words[2]),
            4 => ipc::${concat($name, "4")}($($arg),+, $words[0], $words[1], $words[2], $words[3]),
            _ => unreachable!("register send length"),
        }
    }};
}

/// 根据需要保留的字数选择 0–4 字的接收函数。
#[macro_export]
macro_rules! receive_registers {
    ($name:ident, $count:expr, [$($arg:expr),+]) => {{
        use ::moana_std::ipc;
        match $count {
            0 => {
                let (badge, info) = ipc::${concat($name, "0")}($($arg),+);
                $crate::Packet::new(badge, info, [0; 4])
            },
            1 => {
                let (badge, info, a) = ipc::${concat($name, "1")}($($arg),+);
                $crate::Packet::new(badge, info, [a, 0, 0, 0])
            },
            2 => {
                let (badge, info, a, b) = ipc::${concat($name, "2")}($($arg),+);
                $crate::Packet::new(badge, info, [a, b, 0, 0])
            },
            3 => {
                let (badge, info, a, b, c) = ipc::${concat($name, "3")}($($arg),+);
                $crate::Packet::new(badge, info, [a, b, c, 0])
            },
            4 => {
                let (badge, info, a, b, c, d) = ipc::${concat($name, "4")}($($arg),+);
                $crate::Packet::new(badge, info, [a, b, c, d])
            },
            _ => unreachable!("register receive length"),
        }
    }};
}

/// 按发送字数和接收字数选择组合 IPC 的 25 种接口。
#[macro_export]
macro_rules! exchange_registers {
    ($family:ident, $infix:tt, $send:expr, $receive:expr, [$($arg:expr),+], $words:expr) => {{
        match $send {
            0 => $crate::receive_registers!(${concat($family, "0", $infix)}, $receive, [$($arg),+]),
            1 => $crate::receive_registers!(${concat($family, "1", $infix)}, $receive, [$($arg),+, $words[0]]),
            2 => $crate::receive_registers!(${concat($family, "2", $infix)}, $receive, [$($arg),+, $words[0], $words[1]]),
            3 => $crate::receive_registers!(${concat($family, "3", $infix)}, $receive, [$($arg),+, $words[0], $words[1], $words[2]]),
            4 => $crate::receive_registers!(${concat($family, "4", $infix)}, $receive, [$($arg),+, $words[0], $words[1], $words[2], $words[3]]),
            _ => unreachable!("register send length"),
        }
    }};
}
