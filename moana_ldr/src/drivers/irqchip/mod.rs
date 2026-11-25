//! 加载器的中断控制器驱动。

mod gicv2;
mod gicv3;

pub use gicv2::GicV2;
pub use gicv3::GicV3;
