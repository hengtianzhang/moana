//! 初始化 TLS，依次执行构造、用户入口、析构和退出处理。

use super::termination::ExitCode;
use crate::section;
use crate::tls::{TlsImage, TlsLayout};

unsafe extern "Rust" {
    fn __moana_user_main(argument: usize) -> ExitCode;

    fn __moana_user_exit(code: i32) -> !;
}

/// 供入口汇编计算初始 SP 下方的 TLS 基址，不读取初始 TP。
/// 按镜像对齐向下取整后，该地址也满足 SP 的 16 字节对齐要求。
#[doc(hidden)]
#[inline(always)]
pub extern "C" fn __tls_base(sp: usize) -> usize {
    let layout = TlsLayout::current(section::tdata_start()).expect("invalid TLS image layout");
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
    let image = TlsImage::current().expect("invalid TLS image layout");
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

/// 按表中顺序执行 `.init_array`。
///
/// # Safety
/// 镜像须已映射并完成全局数据初始化，当前线程须已安装 TLS。
#[inline(always)]
unsafe fn run_init_array() {
    let mut next = &raw const __init_array_start;
    let end = &raw const __init_array_end;
    while next < end {
        // SAFETY: 链接器保留并对齐构造函数表，next 指向表中的有效项。
        unsafe {
            next.read()();
            next = next.add(1);
        }
    }
}

/// 逆序执行 `.fini_array`。
///
/// # Safety
/// 用户入口须已正常返回，镜像和当前线程的 TLS 须仍有效。
#[inline(always)]
unsafe fn run_fini_array() {
    let start = &raw const __fini_array_start;
    let mut next = &raw const __fini_array_end;
    while start < next {
        // SAFETY: 链接器保留并对齐析构表，回退后 next 指向表中的有效项。
        unsafe {
            next = next.sub(1);
            next.read()();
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
    // SAFETY: 入口汇编已安装 TLS，镜像已映射并完成全局数据初始化。
    unsafe { run_init_array() };
    // SAFETY: main 宏生成了正确签名的入口包装，运行时初始化已完成。
    let code = unsafe { __moana_user_main(argument) }.value();
    // SAFETY: 用户入口已正常返回，镜像和 TLS 仍有效。
    unsafe { run_fini_array() };
    // SAFETY: 退出宏导出的强符号或下方默认弱符号均遵循此 ABI，且不返回。
    unsafe { __moana_user_exit(code) }
}

/// 默认退出时携带退出码进入 panic；用户镜像可通过 exit 属性宏在链接时替换。
#[linkage = "weak"]
#[unsafe(export_name = "__moana_user_exit")]
fn default_exit(code: i32) -> ! {
    core::panic!("user main returned with code {code} without an exit handler")
}
