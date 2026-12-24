//! Serial console for QEMU virt root tasks.
//!
//! Before `main`, each core reads its logical ID and the core count from the boot information. All
//! cores share a control page and each writes to a 16 KiB ring. A single service thread on CPU0
//! drains the rings to the PL011.
//!
//! On normal return, the destructors flush pending output and CPU0 shuts down QEMU. Call
//! [`skip_auto_shutdown`] to let each core proceed to its exit callback instead.
//!
//! # Boot requirements
//!
//! Grant every core the same zero-initialized shared region of 4 KiB plus 16 KiB per core. Reserve
//! SGI 15 for the console. Only CPU0 needs the PL011 MMIO page and SPI 33.
//!
//! Reserve a virtual window starting at 1 GiB for shared mappings. Leave room below it for the UART
//! page and service stack. Use [`first_free_slot`] to skip the capability slots
//! claimed by the constructor.

#![no_std]
#![feature(const_trait_impl, integer_widen_truncate)]

mod console;
mod macros;
mod ring;
mod server;
mod setup;
mod uart;

#[doc(hidden)]
pub use console::__write;
pub use console::{cpuid, dropped, first_free_slot, flush, print_in_cpu_order, skip_auto_shutdown};
