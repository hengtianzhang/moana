//! 用户程序启动与镜像链接边界。

mod linksym;
mod startup;
mod termination;

pub(crate) use linksym::{
    bss_end, bss_start, data_end, data_start, rodata_end, rodata_start, tbss_end, tbss_start,
    tdata_end, tdata_start, text_end, text_start, tls_align,
};
pub use startup::{__prepare_tls, __start, __tls_base};
pub use termination::{ExitCode, Termination};
