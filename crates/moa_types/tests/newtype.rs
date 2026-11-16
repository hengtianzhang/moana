//! 透明包装宏的公开接口和卫生性测试。

use core::mem::{align_of, size_of};

use moa_types::newtype;

mod constants {
    pub(super) const VALUE: usize = 9;
}

use constants::VALUE as value;

newtype! {
    /// 保存原始寄存器字。
    struct Word(u64);
}

newtype! {
    /// 调用方的常量在类型中仍按原作用域解析。
    struct Bytes([u8; value]);
}

const WORD: Word = Word::from(u64::MAX);
const BYTES: Bytes = Bytes::from([7; value]);

#[test]
fn wrapping_preserves_values_and_layout() {
    assert_eq!(WORD.value(), u64::MAX);
    assert_eq!(size_of::<Word>(), size_of::<u64>());
    assert_eq!(align_of::<Word>(), align_of::<u64>());
    assert!(Word::from(1) < Word::from(2));
    assert_eq!(BYTES.value(), [7; value]);
    assert_eq!(size_of::<Bytes>(), 9);
}

#[test]
fn forwarded_declarations_keep_their_public_method_names() {
    macro_rules! declaration {
        ($name:ident) => {
            newtype! {
                /// 经外层宏转发的类型。
                struct $name(u64);
            }
        };
    }

    declaration!(Forwarded);
    assert_eq!(Forwarded::from(42).value(), 42);
}
