//! Select the appropriate register IPC interface based on message length in the example.

use moana_std::ipc::{Badge, MessageInfo};

/// Message prefix received from registers.
#[derive(Debug)]
pub struct Packet {
    /// Send the capability's badge.
    pub badge: Badge,
    /// Kernel return message header.
    pub info: MessageInfo,
    /// The values returned by the selected receive function in several registers. The remaining
    /// elements are used only for padding.
    pub words: [u64; 4],
}

impl Packet {
    /// Construct the message prefix obtained from the registers.
    pub const fn new(badge: Badge, info: MessageInfo, words: [u64; 4]) -> Self {
        Self { badge, info, words }
    }

    /// Verify the full message length and the caller-preserved prefix.
    ///
    /// # Panics
    ///
    /// Panics if the received message differs from the expected message.
    pub fn check(&self, badge: u64, label: u64, words: &[u64], kept: usize) {
        assert_eq!(self.badge.value(), badge);
        assert_eq!(self.info, MessageInfo::new(label, words.len() as u64));
        let visible = kept.min(words.len());
        assert_eq!(&self.words[..visible], &words[..visible]);
    }
}

/// Select the send or reply function for a message of 0–4 words.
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

/// Choose a receive function that retains the requested prefix of zero through four words.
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

/// Select among 25 IPC interface combinations based on send and receive word counts.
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
