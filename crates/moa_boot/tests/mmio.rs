//! Verify the construction of the shared MMIO range table.

use moa_boot::const_mmio_table;
use moa_uapi::PhysRange;

#[test]
fn preserves_range_order_across_groups() {
    let ranges = const {
        const_mmio_table(&[
            &[PhysRange::new(8, 10)],
            &[],
            &[PhysRange::new(1, 3), PhysRange::new(20, 24)],
            &[PhysRange::new(5, 6)],
        ])
    };
    assert!(ranges.iter().map(|r| (r.start.value(), r.end.value())).eq([
        (8, 10),
        (1, 3),
        (20, 24),
        (5, 6),
    ]));
    assert_eq!(const { const_mmio_table(&[]) }, [] as [PhysRange; 0]);
}
