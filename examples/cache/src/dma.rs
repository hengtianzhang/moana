//! 使用 QEMU `fw_cfg` 的 DMA 读取验证设备写入对 CPU 可见。

use core::{array, ptr, slice};

use moana_std::boot::BootMemoryKind;
use moana_std::cap::{self, Cap, CapRights, ObjectType, VmAttributes};
use moana_std::moa::mmio::{readb_relaxed, writeq, writew_relaxed};
use moana_std::moa::sizes::Sizes;
use qsupport::{Setup, counter, millis, tick_rate};

const FW_CFG_PA: u64 = 0x0902_0000;
const FW_CFG_VA: usize = usize::SZ_32M + usize::SZ_4K;
const BUFFER: usize = FW_CFG_VA + usize::SZ_4K;

const SELECT: usize = 8;
const DMA_ADDRESS: usize = 16;
const FILE_DIRECTORY: u16 = 0x19;
const DMA_READ: u32 = 1 << 1;
const DMA_SELECT: u32 = 1 << 3;
const FILE: &[u8] = b"opt/moana/cache";
const PAYLOAD: &[u8] = b"moana-dma";

#[repr(C)]
struct Descriptor {
    control: u32,
    length: u32,
    address: u64,
}

pub(super) unsafe fn demonstrate(setup: &mut Setup) {
    let Some(region) = setup.memory.iter().find(|region| {
        region.kind == BootMemoryKind::Device && region.range.start.value() == FW_CFG_PA
    }) else {
        qruntime::println!("  No fw_cfg DMA device in this boot configuration");
        return;
    };
    // SAFETY: CPU0 的启动配置独占 fw_cfg MMIO 页，DMA 仅写入示例分配的页。
    unsafe {
        let slot = setup.slots(1);
        cap::untyped_retype(Cap::from(region.slot), ObjectType::Page4K, 0, &setup.root, slot, 1, 0)
            .expect("retype fw_cfg frame");
        setup.map(
            Cap::from(slot),
            Setup::vspace(),
            FW_CFG_VA as u64,
            CapRights::READ | CapRights::WRITE,
            VmAttributes::DEVICE,
        );
        let file = file_selector();
        let frame = setup.page(BUFFER as u64);
        let physical = cap::page_get_address(frame).expect("DMA physical address").value();
        let data_offset = usize::SZ_256;
        let target = ptr::with_exposed_provenance_mut::<u8>(BUFFER + data_offset);
        target.write_bytes(0xff, PAYLOAD.len());
        let descriptor = ptr::with_exposed_provenance_mut::<Descriptor>(BUFFER);
        descriptor.write(Descriptor {
            control: ((u32::from(file) << 16) | DMA_SELECT | DMA_READ).to_be(),
            length: u32::try_from(PAYLOAD.len()).unwrap().to_be(),
            address: (physical + data_offset as u64).to_be(),
        });
        let end = (data_offset + PAYLOAD.len()) as u64;
        cap::page_clean_invalidate_data(frame, 0, end).expect("prepare DMA buffer");
        writeq(FW_CFG_VA + DMA_ADDRESS, physical.to_be());

        let deadline = counter() + tick_rate().nanos_to_ticks_ceil(millis(50)).unwrap();
        loop {
            cap::page_invalidate_data(frame, 0, size_of::<Descriptor>() as u64)
                .expect("invalidate DMA descriptor");
            let control = u32::from_be((&raw const (*descriptor).control).read_volatile());
            if control == 0 {
                break;
            }
            assert_eq!(control & 1, 0, "fw_cfg DMA error");
            assert!(counter() < deadline, "fw_cfg DMA did not complete");
        }
        cap::page_invalidate_data(frame, data_offset as u64, end).expect("read DMA result");
        assert_eq!(slice::from_raw_parts(target, PAYLOAD.len()), PAYLOAD);
        qruntime::println!("  fw_cfg DMA: received moana-dma");
    }
}

unsafe fn file_selector() -> u16 {
    // SAFETY: 调用者已独占和映射 QEMU fw_cfg 寄存器页。
    unsafe {
        writew_relaxed(FW_CFG_VA + SELECT, FILE_DIRECTORY.to_be());
        let read = |_| readb_relaxed(FW_CFG_VA);
        let files = u32::from_be_bytes(array::from_fn(read));
        for _ in 0..files {
            let size = u32::from_be_bytes(array::from_fn(read));
            let selector = u16::from_be_bytes(array::from_fn(read));
            let _reserved: [u8; 2] = array::from_fn(read);
            let name: [u8; 56] = array::from_fn(read);
            let length = name.iter().position(|&byte| byte == 0).unwrap_or(name.len());
            if &name[..length] == FILE {
                assert!(u64::from(size) >= PAYLOAD.len() as u64);
                return selector;
            }
        }
    }
    panic!("missing fw_cfg DMA fixture");
}
