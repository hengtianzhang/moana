//! TLS 模板布局、边界及区域初始化的公开接口测试。

use moana_std::tls::TlsImage;

#[repr(align(64))]
struct Area([u8; 256]);

#[test]
fn aligned_tls_copies_template_and_zeroes_only_its_region() {
    let image = TlsImage::new(&[1, 3, 5, 7], 50, 64).unwrap();
    assert_eq!(image.align(), 64);
    assert_eq!(image.size(), 114);
    let mut first = Area([0xa5; 256]);
    let mut second = Area([0x5a; 256]);
    let first_ptr = first.0.as_mut_ptr();
    let second_ptr = second.0.as_mut_ptr();
    // SAFETY: 两块区域均独立、对齐、容量充足，且不与模板重叠。
    unsafe {
        assert_eq!(image.init(first_ptr), first_ptr);
        assert_eq!(image.init(second_ptr), second_ptr);
    }
    assert_eq!(first.0[..64], [0; 64]);
    assert_eq!(first.0[64..68], [1, 3, 5, 7]);
    assert_eq!(first.0[68..114], [0; 46]);
    assert_eq!(first.0[114..], [0xa5; 142]);
    assert_eq!(second.0[114..], [0x5a; 142]);
    first.0[64] = 99;
    assert_eq!(first.0[64], 99);
    assert_eq!(second.0[64], 1);
}

#[test]
fn empty_tls_keeps_the_aarch64_abi_header() {
    let image = TlsImage::new(&[], 0, 1).unwrap();
    assert_eq!(image.align(), 16);
    assert_eq!(image.size(), 16);
}

#[test]
fn tls_layout_accepts_the_largest_valid_region() {
    let image = TlsImage::new(&[], isize::MAX as usize - 64, 64).unwrap();
    assert_eq!(image.align(), 64);
    assert_eq!(image.size(), isize::MAX as usize);
}

#[test]
fn malformed_tls_layouts_are_rejected_before_writing() {
    assert!(TlsImage::new(&[], 0, 0).is_err());
    assert!(TlsImage::new(&[], 0, 3).is_err());
    assert!(TlsImage::new(&[1, 2], 1, 16).is_err());
    assert!(TlsImage::new(&[], usize::MAX, 16).is_err());
    assert!(TlsImage::new(&[], isize::MAX as usize, 16).is_err());
    assert!(TlsImage::new(&[], 0, 1 << (usize::BITS - 1)).is_err());
}
