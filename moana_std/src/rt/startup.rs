//! 初始化 TLS，依次执行构造、用户入口、析构和退出处理。

use super::termination::ExitCode;
use crate::boot;
use crate::tls::{TlsImage, TlsLayout};

unsafe extern "Rust" {
    fn __moana_user_main() -> ExitCode;

    fn __moana_user_exit(code: i32) -> !;
}

/// 供入口汇编计算初始 SP 下方的 TLS 基址，不读取初始 TP。
/// 按镜像对齐向下取整后，该地址也满足 SP 的 16 字节对齐要求。
#[doc(hidden)]
#[inline(always)]
pub extern "C" fn __tls_base(sp: usize) -> usize {
    let layout = TlsLayout::current();
    moa_align::align_down(sp - layout.size, layout.align)
}

/// 为入口汇编初始化首线程的 TLS，返回待安装的 TP。
/// 本函数只初始化内存，不修改当前线程指针，也不访问线程局部变量。
///
/// # Safety
///
/// area 须为 [`__tls_base`] 返回的地址，入口汇编须已将 SP 调整到此处。
/// 初始 SP 下方须有足够的可写空间，容纳 TLS 区域、对齐填充与运行时栈帧。
/// 区域须与执行栈、模板分离，并在线程停止访问 TLS 前保持有效。
#[doc(hidden)]
#[inline(always)]
pub unsafe extern "C" fn __prepare_tls(area: usize) -> *mut u8 {
    let image = TlsImage::current();
    // SAFETY: 调用者保证入口汇编预留了完整区域，且与执行栈、模板不重叠。
    unsafe { image.init(area as *mut u8) }
}

type ArrayFn = unsafe extern "C" fn();

unsafe extern "C" {
    // 两个表的末端都是排他边界，空表的起止地址相等。
    static __init_array_start: ArrayFn;
    static __init_array_end: ArrayFn;
    static __fini_array_start: ArrayFn;
    static __fini_array_end: ArrayFn;
}

/// 正序执行构造表，或逆序执行析构表。
///
/// # Safety
/// 镜像和 TLS 须已就绪；执行析构表时，用户入口须已正常返回。
#[inline(always)]
unsafe fn run_array<const REVERSE: bool>() {
    let (mut start, mut end) = if REVERSE {
        (&raw const __fini_array_start, &raw const __fini_array_end)
    } else {
        (&raw const __init_array_start, &raw const __init_array_end)
    };
    while start < end {
        // SAFETY: 非空区间的两个游标均在表内或排他末端，取出的表项有效且可调用。
        unsafe {
            let slot = if REVERSE {
                end = end.sub(1);
                end
            } else {
                let slot = start;
                start = start.add(1);
                slot
            };
            slot.read()();
        }
    }
}

/// TLS 安装后运行构造、用户入口、析构与退出处理。
/// 每个程序实例只进入一次，普通线程不重复执行全局构造与析构。
///
/// # Safety
///
/// 入口汇编须已安装本线程的完整 TLS，启动状态须满足 [`main`](macro@crate::main) 的契约。
/// 从进入本函数起，线程须保持 TP 不变。
#[doc(hidden)]
pub unsafe extern "C" fn __start(argument: usize) -> ! {
    boot::set_bootarg(argument);
    // SAFETY: 构造表已由链接器排好序，镜像和 TLS 已就绪。
    unsafe { run_array::<false>() };
    // SAFETY: main 宏生成了正确签名的入口包装，运行时初始化已完成。
    let code = unsafe { __moana_user_main() }.value();
    // SAFETY: 用户入口已正常返回，镜像中的析构表和 TLS 仍有效。
    unsafe { run_array::<true>() };
    // SAFETY: 退出宏导出的强符号或下方默认弱符号均遵循此 ABI，且不返回。
    unsafe { __moana_user_exit(code) }
}

/// 默认退出时携带退出码进入 panic；用户镜像可通过 exit 属性宏在链接时替换。
#[linkage = "weak"]
#[unsafe(export_name = "__moana_user_exit")]
fn default_exit(code: i32) -> ! {
    core::panic!("user main returned with code {code} without an exit handler")
}
