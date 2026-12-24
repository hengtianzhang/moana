//! Allocate contiguous LPIs per-core based on static routing.

use core::ops::Range;

use moa_boot::{BootLpis, FIRST_LPI};

use crate::config::{ItsConfig, ItsDevice, LoaderConfig};

pub(super) fn lpi_range(its: &ItsConfig, cpuid: usize) -> Range<u32> {
    let mut base = FIRST_LPI;
    let mut end = FIRST_LPI;
    for &target in its.devices.iter().flat_map(|device| device.targets) {
        base += u32::from(usize::from(target) < cpuid);
        end += u32::from(usize::from(target) <= cpuid);
    }
    base..end
}

pub(super) fn routes_for(
    its: &ItsConfig,
    target: usize,
) -> impl Iterator<Item = (&ItsDevice, u32, u32)> {
    its.devices
        .iter()
        .flat_map(move |device| {
            device.targets.iter().copied().enumerate().filter_map(move |(vector, cpu)| {
                (usize::from(cpu) == target).then_some((device, u32::try_from(vector).unwrap()))
            })
        })
        .zip(lpi_range(its, target))
        .map(|((device, vector), intid)| (device, vector, intid))
}

pub(crate) fn boot_lpis<C: LoaderConfig>(cpuid: usize) -> BootLpis {
    let range = lpi_range(&C::ITS, cpuid);
    BootLpis {
        base: if range.is_empty() { FIRST_LPI } else { range.start },
        count: range.end - range.start,
    }
}

#[cfg(test)]
mod tests {
    use moa_boot::FIRST_LPI;
    use moa_uapi::PhysAddr;

    use super::{lpi_range, routes_for};
    use crate::config::{ItsConfig, ItsDevice, ItsInstance};

    #[test]
    fn assigns_unique_lpis_across_instances_and_keeps_cpu_ranges_contiguous() {
        const CONFIG: ItsConfig = ItsConfig {
            instances: &[ItsInstance { base: PhysAddr::from(0x10000) }, ItsInstance {
                base: PhysAddr::from(0x30000),
            }],
            devices: &[
                ItsDevice { its: 0, device_id: 8, first_event: 4, targets: &[2, 0] },
                ItsDevice { its: 1, device_id: 8, first_event: 7, targets: &[0, 2] },
            ],
        };
        assert_eq!(lpi_range(&CONFIG, 1), FIRST_LPI + 2..FIRST_LPI + 2);
        let mut lpis = routes_for(&CONFIG, 0)
            .chain(routes_for(&CONFIG, 2))
            .map(|(device, vector, intid)| (device.its, vector, intid));
        assert_eq!(lpis.next(), Some((0, 1, FIRST_LPI)));
        assert_eq!(lpis.next(), Some((1, 0, FIRST_LPI + 1)));
        assert_eq!(lpis.next(), Some((0, 0, FIRST_LPI + 2)));
        assert_eq!(lpis.next(), Some((1, 1, FIRST_LPI + 3)));
        assert_eq!(lpis.next(), None);
    }
}
