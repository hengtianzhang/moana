//! `moa_bitflags::bitflags!` 的集成测试：

moa_bitflags::bitflags! {
    /// 基本权限与组合常量。
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Perms: u32 {
        /// 可读。
        const R = 1 << 0;
        /// 可写。
        const W = 1 << 1;
        /// 可执行。
        const X = 1 << 2;
        /// 可读写。
        const RW = Self::R.value() | Self::W.value();
    }

    // 底层为 usize，覆盖高位
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Big: usize {
        const HI = 1 << (usize::BITS - 1);
    }
}

#[test]
fn basic_ops() {
    let p = Perms::R | Perms::W;
    assert_eq!(p.value(), 0b011);
    assert!(p.contains(Perms::R));
    assert!(p.contains(Perms::W));
    assert!(p.contains(Perms::RW));
    assert!(!p.contains(Perms::X));
    assert!(p.intersects(Perms::W));
    assert_eq!((p - Perms::W).value(), Perms::R.value());
    assert_eq!((p & Perms::W).value(), Perms::W.value());
    assert_eq!((p ^ Perms::R).value(), Perms::W.value());
}

#[test]
fn combo_const_and_all() {
    assert_eq!(Perms::RW.value(), 0b011);
    // all = 所有声明位的并集，组合常量幂等
    assert_eq!(Perms::all().value(), 0b111);
    assert_eq!((!Perms::R).value(), 0b110); // Not 截断到已知位
}

#[test]
fn try_from_variants() {
    assert_eq!(Perms::try_from(0b101).map(Perms::value), Some(0b101));
    assert!(Perms::try_from(0b1000).is_none()); // 含未知位
    assert_eq!(Perms::from_truncated(0b1101).value(), 0b101); // 丢弃未知位
    assert_eq!(Perms::from(0b1101).value(), 0b1101); // 原样保留
}

#[test]
fn mutating() {
    let mut p = Perms::empty();
    assert!(p.is_empty());
    p.insert(Perms::R);
    p.set(Perms::X, true);
    p.toggle(Perms::W);
    assert_eq!(p.value(), 0b111);
    p.remove(Perms::X);
    assert_eq!(p.value(), 0b011);
}

#[test]
fn empty_is_zero() {
    assert_eq!(Perms::empty().value(), 0);
}

#[test]
fn usize_backing() {
    assert_eq!(Big::HI.value(), 1usize << (usize::BITS - 1));
}

// const fn 方法与运算符一一对应，可在 const 上下文使用
const UNION: Perms = Perms::R.union(Perms::W);
const INTERSECTION: Perms = Perms::RW.intersection(Perms::W);
const DIFFERENCE: Perms = Perms::RW.difference(Perms::W);
const SYMMETRIC: Perms = Perms::RW.symmetric_difference(Perms::all());
const COMPLEMENT: Perms = Perms::R.complement();
const IS_ALL: [bool; 2] = [Perms::all().is_all(), Perms::RW.is_all()];

#[test]
fn const_methods_match_operators() {
    assert_eq!(UNION, Perms::R | Perms::W);
    assert_eq!(INTERSECTION, Perms::RW & Perms::W);
    assert_eq!(DIFFERENCE, Perms::RW - Perms::W);
    assert_eq!(SYMMETRIC, Perms::RW ^ Perms::all());
    assert_eq!(SYMMETRIC, Perms::X);
    assert_eq!(COMPLEMENT, !Perms::R);
    assert_eq!(IS_ALL, [true, false]);
}

#[test]
fn predicates_cover_negative_cases() {
    assert!(Perms::R.contains(Perms::empty()));
    assert!(Perms::empty().contains(Perms::empty()));
    assert!(!Perms::R.intersects(Perms::W));
    assert!(!Perms::R.intersects(Perms::empty()));
    assert!(!Perms::R.is_empty());

    let mut p = Perms::all();
    p.set(Perms::W, false);
    assert_eq!(p, Perms::R | Perms::X);
}

#[test]
fn operator_assign_matches_operators() {
    let mut p = Perms::R;
    p |= Perms::W;
    assert_eq!(p, Perms::RW);
    p ^= Perms::X;
    assert_eq!(p, Perms::all());
    p -= Perms::R;
    assert_eq!(p, Perms::W | Perms::X);
    p &= Perms::W;
    assert_eq!(p, Perms::W);
}

#[test]
fn unknown_bits_survive_except_complement() {
    const UNKNOWN: u32 = 1 << 31;
    let p = Perms::from(UNKNOWN | Perms::RW.value());

    // 普通位运算保留未知位
    assert_eq!((p - Perms::W).value(), UNKNOWN | Perms::R.value());
    assert_eq!(p.difference(Perms::W).value(), UNKNOWN | Perms::R.value());
    assert_eq!((p | Perms::X).value(), UNKNOWN | Perms::all().value());
    assert_eq!((p ^ Perms::R).value(), UNKNOWN | Perms::W.value());
    let mut removed = p;
    removed.remove(Perms::W);
    assert_eq!(removed.value(), UNKNOWN | Perms::R.value());

    // 补集截断到已声明的位，因此 `& !X` 会顺带清掉未知位
    assert_eq!((!p).value(), Perms::X.value());
    assert_eq!(p.complement().value(), Perms::X.value());
    assert_eq!((p & !Perms::W).value(), Perms::R.value());

    // all/is_all 只看已声明的位
    assert!(!p.is_all());
    assert!((p | Perms::X).is_all());
    assert!(Perms::try_from(p.value()).is_none());
    assert_eq!(Perms::from_truncated(p.value()), Perms::RW);
}
