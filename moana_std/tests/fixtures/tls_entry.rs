//! 在 QEMU EL0 中验证线程首次 TLS 访问和程序启动回调。
//! 引导代码按 `UserContext` 恢复启动寄存器；这里不执行内核 TCB 系统调用。

#![no_std]
#![no_main]
#![feature(thread_local)]
#![cfg(all(target_arch = "aarch64", target_os = "none", target_abi = ""))]

use core::arch::{asm, global_asm};
use core::mem::{MaybeUninit, align_of, offset_of};
use core::panic::PanicInfo;
use core::ptr;

use moa_sizes::Sizes;
use moana_std::{IpcBuffer, TlsImage, UserContext};

const ARGUMENT: usize = 0x1357_2468;

#[repr(C, align(64))]
struct Area([u8; usize::SZ_16K]);

static mut STACK: Area = Area([0; usize::SZ_16K]);

static mut TLS: Area = Area([0; usize::SZ_16K]);

#[repr(C, align(64))]
struct Aligned(u64);

#[thread_local]
static mut DATA: Aligned = Aligned(0x1234_5678_9abc_def0);

#[thread_local]
static mut ZERO: u64 = 0;

static mut BUFFER: MaybeUninit<IpcBuffer> = MaybeUninit::uninit();

static mut CONTEXT: MaybeUninit<UserContext> = MaybeUninit::uninit();

unsafe extern "C" {
    fn _start(argument: usize) -> !;
}

// 通用 ELF loader 从镜像入口启动 CPU；在 EL1 准备上下文，再恢复到 EL0。
// raspi3b 的 RAM 包含用户链接器使用的 4 MiB 地址，不需要修改生产链接脚本。
global_asm!(
    ".global __tls_test_boot",
    "__tls_test_boot:",
    "adrp x0, {stack}",
    "add x0, x0, :lo12:{stack}",
    "add x0, x0, #{stack_size}",
    "mov sp, x0",
    "msr tpidr_el0, xzr",
    "mrs x1, CurrentEL",
    "cmp x1, #12",
    "b.ne 2f",
    "mov x1, #0x501",
    "msr scr_el3, x1",
    "msr cptr_el3, xzr",
    "msr sp_el2, x0",
    "adr x1, 2f",
    "msr elr_el3, x1",
    "mov x1, #0x3c9",
    "msr spsr_el3, x1",
    "eret",
    "2:",
    "mrs x1, CurrentEL",
    "cmp x1, #8",
    "b.ne 3f",
    "mov x1, #0x80000000",
    "msr hcr_el2, x1",
    "msr cptr_el2, xzr",
    "msr sp_el1, x0",
    "adr x1, 3f",
    "msr elr_el2, x1",
    "mov x1, #0x3c5",
    "msr spsr_el2, x1",
    "eret",
    "3:",
    "mov x1, #0x300000",
    "msr cpacr_el1, x1",
    "isb",
    "bl {prepare}",
    "ldr x1, [x0, #{context_sp}]",
    "msr sp_el0, x1",
    "ldr x1, [x0, #{context_tp}]",
    "msr tpidr_el0, x1",
    "ldr x1, [x0, #{context_pc}]",
    "msr elr_el1, x1",
    "ldr x1, [x0, #{context_spsr}]",
    "msr spsr_el1, x1",
    "ldr x0, [x0, #{context_x0}]",
    "eret",
    stack = sym STACK,
    stack_size = const usize::SZ_16K,
    prepare = sym prepare,
    context_pc = const offset_of!(UserContext, frame.pc),
    context_sp = const offset_of!(UserContext, frame.sp),
    context_spsr = const offset_of!(UserContext, frame.spsr),
    context_x0 = const offset_of!(UserContext, frame.x0),
    context_tp = const offset_of!(UserContext, integer.tpidr_el0),
);

fn image() -> TlsImage<'static> {
    let image = TlsImage::current().unwrap();
    assert_eq!(TlsImage::current_size().unwrap(), image.size());
    assert!(image.size() <= usize::SZ_16K);
    assert!(image.align() <= align_of::<Area>());
    image
}

extern "C" fn prepare() -> *const UserContext {
    let area = (&raw mut TLS).cast::<u8>();
    let mut context = UserContext::default();
    context.frame.sp = &raw const STACK as u64 + u64::SZ_16K;
    context.frame.spsr = 0x3c0;
    context.frame.x0 = ARGUMENT as u64;
    context.frame.pc = match env!("TLS_ENTRY_CASE") {
        "thread" => thread_main as *const () as u64,
        "thread_loop" => thread_loop as *const () as u64,
        "startup_zero" | "startup_nonzero" => _start as *const () as u64,
        _ => panic!("unknown TLS test case"),
    };
    match env!("TLS_ENTRY_CASE") {
        "thread" | "thread_loop" => {
            // SAFETY: 静态区域独占、对齐且足够大，模板取自同一镜像；这里不访问当前 TLS。
            context.integer.tpidr_el0 = unsafe { image().init(area) } as u64;
        },
        "startup_nonzero" => {
            // 无效的非零 TP 不能被首线程沿用；栈顶只按 16 字节对齐，低于 TLS 要求。
            context.integer.tpidr_el0 = 1;
            context.frame.sp -= u64::SZ_16;
        },
        _ => {},
    }
    // SAFETY: 引导代码单线程执行，静态上下文在返回后仍有效，由汇编读取后恢复。
    unsafe { (&raw mut CONTEXT).write(MaybeUninit::new(context)) };
    (&raw const CONTEXT).cast()
}

fn thread_pointer() -> usize {
    let tp: usize;
    // SAFETY: EL0 可以读取自身 TP；不标记 pure，以便各阶段实际核验寄存器。
    unsafe { asm!("mrs {tp}, tpidr_el0", tp = out(reg) tp, options(nomem, nostack)) };
    tp
}

fn check_layout() {
    let tp = thread_pointer();
    let sp: usize;
    // SAFETY: 读取当前 SP 不访问内存，也不改变运行状态。
    unsafe { asm!("mov {sp}, sp", sp = out(reg) sp, options(nomem, nostack)) };
    assert!(moa_align::is_aligned(sp, usize::SZ_16));
    assert!(sp >= &raw const STACK as usize);
    // SAFETY: 引导代码已填写静态上下文，恢复线程后不会再修改它。
    let initial_sp = unsafe { (*(&raw const CONTEXT).cast::<UserContext>()).frame.sp };
    let initial_sp = usize::try_from(initial_sp).unwrap();
    assert!(sp <= initial_sp);
    let image = image();
    assert!(moa_align::is_aligned(tp, image.align()));
    match env!("TLS_ENTRY_CASE") {
        "thread" | "thread_loop" => assert_eq!(tp, &raw const TLS as usize),
        _ => {
            assert_eq!(tp, moana_std::__tls_base(initial_sp));
            assert!(tp >= sp);
            assert!(tp + image.size() <= initial_sp);
            assert!(initial_sp - (tp + image.size()) < image.align());
        },
    }
}

// 强制合并入口中的访问，使优化器可以在各入口内部自由提前计算 TLS 地址。
#[inline(always)]
fn first_access() {
    assert!(moana_std::ipc_buffer().is_null());
    // SAFETY: 只在 TLS 安装后的入口或构造函数中调用，区域由本测试独占。
    unsafe {
        assert_eq!({ DATA.0 }, 0x1234_5678_9abc_def0);
        assert_eq!({ ZERO }, 0);
        assert!(moa_align::is_aligned(&raw const DATA as usize, align_of::<Aligned>()));
        DATA.0 = 42;
        ZERO = ARGUMENT as u64;
        IpcBuffer::init((&raw mut BUFFER).cast());
        moana_std::set_ipc_buffer((&raw mut BUFFER).cast());
    }
    assert_eq!(moana_std::ipc_buffer(), (&raw mut BUFFER).cast());
    check_layout();
}

extern "C" fn thread_main(argument: usize) -> ! {
    first_access();
    assert_eq!(argument, ARGUMENT);
    finish(0)
}

extern "C" fn thread_loop(argument: usize) -> ! {
    assert_eq!(argument, ARGUMENT);
    let tp = thread_pointer();
    for i in 0..(argument & 3) + 2 {
        if i == 0 {
            first_access();
        }
        // SAFETY: 只阻止内存值被跨迭代复用，TLS 地址仍允许被提前计算。
        unsafe { asm!("nop", options(nostack)) };
        assert_eq!(moana_std::ipc_buffer(), (&raw mut BUFFER).cast());
        // SAFETY: TLS 已由上下文恢复安装，首次迭代已完成相应字段的写入。
        unsafe {
            assert_eq!({ DATA.0 }, 42);
            assert_eq!({ ZERO }, ARGUMENT as u64);
        }
        assert_eq!(thread_pointer(), tp);
    }
    finish(0)
}

extern "C" fn constructor() {
    first_access();
}

#[used]
#[unsafe(link_section = ".init_array")]
static INIT: extern "C" fn() = constructor;

#[moana_std::main]
fn main(argument: usize) -> i32 {
    assert_eq!(argument, ARGUMENT);
    assert_eq!(moana_std::ipc_buffer(), (&raw mut BUFFER).cast());
    // SAFETY: 构造函数已验证并修改当前线程的 TLS。
    unsafe {
        assert_eq!({ DATA.0 }, 42);
        assert_eq!({ ZERO }, ARGUMENT as u64);
        ZERO = 7;
    }
    23
}

extern "C" fn destructor() {
    // SAFETY: 程序入口已经返回，TLS 区域仍由当前线程独占。
    unsafe {
        assert_eq!({ ZERO }, 7);
        ZERO = 9;
        moana_std::set_ipc_buffer(ptr::null_mut());
    }
}

#[used]
#[unsafe(link_section = ".fini_array")]
static FINI: extern "C" fn() = destructor;

#[moana_std::exit]
fn on_exit(code: i32) -> ! {
    assert_eq!(code, 23);
    assert!(moana_std::ipc_buffer().is_null());
    // SAFETY: 析构函数已更新当前线程的 TLS，退出前存储仍有效。
    unsafe { assert_eq!({ ZERO }, 9) };
    check_layout();
    finish(0)
}

#[moana_std::panic]
fn on_panic(_info: &PanicInfo<'_>) -> ! {
    finish(1)
}

fn finish(code: u64) -> ! {
    let status = [0x20026_u64, code];
    // SAFETY: QEMU 开启 EL0 semihosting，SYS_EXIT_EXTENDED 读取两个有效的 u64。
    unsafe {
        asm!(
            "hlt #0xf000",
            "brk #0",
            in("x0") 0x20_u64,
            in("x1") status.as_ptr(),
            options(noreturn),
        );
    }
}
