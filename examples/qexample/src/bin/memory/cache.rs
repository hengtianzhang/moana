//! Maintain caches through both `Frame` and `VSpace`.
//!
//! Check both ends of a data range, then rewrite code and verify its new return value. With the
//! `fw_cfg` device page mapped, also perform cache maintenance around DMA transfers.

#![no_std]
#![cfg_attr(not(test), no_main)]

use core::{array, fmt, ptr, slice, str};

use moana_std::boot::BootMemoryKind;
use moana_std::cap::{self, Cap, CapRights, ObjectType, VmAttributes};
use moana_std::moa::mmio::{readb_relaxed, writeq, writew_relaxed};
use moana_std::moa::sizes::Sizes;
use qsupport::{Setup, boot_info, counter, millis, tick_rate};

const BASE: usize = usize::SZ_32M;

// `AArch64` instruction encoding. Returns a memory barrier to prevent
// speculative execution ordering.
const MOVZ_W0: u32 = 0x5280_0000;
const RET: u32 = 0xd65f_03c0;
const DSB_SY: u32 = 0xd503_3f9f;
const ISB: u32 = 0xd503_3fdf;
const IMMEDIATE_SHIFT: u32 = 5;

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

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(|| {
        if qruntime::cpuid() == 0 {
            // SAFETY: Core exclusive code test page, device, and DMA buffer.
            unsafe {
                let mut setup = Setup::new(boot_info(), qruntime::first_free_slot());
                qruntime::println!("CPU0  Cache maintenance");
                print_row("Check", "Operation", &format_args!("Observed"));
                demonstrate(&mut setup);
                demonstrate_dma(&mut setup);
            }
        }
    });
}

unsafe fn demonstrate(setup: &mut Setup) {
    // SAFETY: Execute the full instruction only after synchronization. Remapping
    // occurs between the two calls.
    unsafe {
        let base = BASE as u64;
        let space = Setup::vspace();
        let frame = setup.page(base);
        let data = ptr::with_exposed_provenance_mut::<u64>(BASE);
        let bytes = u64::SZ_256;
        let end = base + bytes;
        let tail = data.add(usize::SZ_256 / size_of::<u64>() - 1);

        data.write_volatile(31);
        tail.write_volatile(71);
        cap::page_clean_data(frame, 0, bytes).expect("Frame clean");
        cap::page_invalidate_data(frame, 0, bytes).expect("Frame invalidate");
        assert_eq!(data.read_volatile(), 31);
        assert_eq!(tail.read_volatile(), 71);
        data.write_volatile(32);
        tail.write_volatile(72);
        cap::page_clean_invalidate_data(frame, 0, bytes).expect("Frame clean+invalidate");
        let frame_readback = data.read_volatile();
        assert_eq!(frame_readback, 32);
        assert_eq!(tail.read_volatile(), 72);

        data.write_volatile(41);
        tail.write_volatile(81);
        cap::vspace_clean_data(space, base, end).expect("VSpace clean");
        cap::vspace_invalidate_data(space, base, end).expect("VSpace invalidate");
        assert_eq!(data.read_volatile(), 41);
        assert_eq!(tail.read_volatile(), 81);
        data.write_volatile(42);
        tail.write_volatile(82);
        cap::vspace_clean_invalidate_data(space, base, end).expect("VSpace clean+invalidate");
        let vspace_readback = data.read_volatile();
        assert_eq!(vspace_readback, 42);
        assert_eq!(tail.read_volatile(), 82);

        print_row(
            "Data cache",
            "Clean and invalidate a range",
            &format_args!("{bytes} bytes via Frame and VSpace, both ends checked"),
        );

        // Write the first version of the instruction and sync, then make the Frame executable.
        let code = data.cast::<u32>();
        code.write_volatile(MOVZ_W0 | (7 << IMMEDIATE_SHIFT));
        code.add(1).write_volatile(RET);
        code.add(2).write_volatile(DSB_SY);
        code.add(3).write_volatile(ISB);
        cap::page_unify_instruction(frame, 0, bytes).expect("Frame instruction unify");
        cap::page_map(frame, space, base, CapRights::READ, VmAttributes::DEFAULT)
            .expect("make code executable");
        let first = execute();
        assert_eq!(first, 7);

        cap::page_map(frame, space, base, CapRights::READ | CapRights::WRITE, VmAttributes::UXN)
            .expect("make code writable");
        // Rewrite the return value, contrasting with the previous Frame interface usage. This round
        // synchronizes according to VSpace.
        code.write_volatile(MOVZ_W0 | (19 << IMMEDIATE_SHIFT));
        cap::vspace_unify_instruction(space, base, end).expect("VSpace instruction unify");
        cap::page_map(frame, space, base, CapRights::READ, VmAttributes::DEFAULT)
            .expect("make rewritten code executable");
        let rewritten = execute();
        assert_eq!(rewritten, 19);
        print_row(
            "Instruction cache",
            "Rewrite and sync a function",
            &format_args!("Returned {first} before, {rewritten} after"),
        );
    }
}

unsafe fn execute() -> u32 {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            // SAFETY: The caller has installed and synchronized instructions conforming to the
            // zero-argument, return-u32 calling convention.
            let function = unsafe { core::mem::transmute::<usize, fn() -> u32>(BASE) };
            function()
        },
        _ => {
            unreachable!()
        },
    }
}

unsafe fn demonstrate_dma(setup: &mut Setup) {
    let Some(region) = setup.memory.iter().find(|region| {
        region.kind == BootMemoryKind::Device && region.range.start.value() == FW_CFG_PA
    }) else {
        print_row("DMA", "Read fw_cfg into RAM", &format_args!("Skipped: no fw_cfg device page"));
        return;
    };
    // SAFETY: CPU0's boot configuration exclusively occupies the fw_cfg MMIO page, with DMA writing
    // only to the example-allocated page.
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
        // Clear the cache before initiating DMA, write back data to device, invalidate the cache,
        // and verify its contents.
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
        let received = slice::from_raw_parts(target, PAYLOAD.len());
        assert_eq!(received, PAYLOAD);
        let text = str::from_utf8(received).expect("UTF-8 DMA payload");
        print_row(
            "DMA",
            "fw_cfg writes directly to RAM",
            &format_args!("CPU read {text:?} after invalidation"),
        );
    }
}

fn print_row(check: &str, operation: &str, observed: &fmt::Arguments<'_>) {
    qruntime::println!("  {check:<18}  {operation:<29}  {observed}");
}

unsafe fn file_selector() -> u16 {
    // SAFETY: Caller has exclusively and mapped QEMU fw_cfg register page.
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
