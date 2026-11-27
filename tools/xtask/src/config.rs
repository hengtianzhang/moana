//! 构建矩阵的策略数据：交叉编译目标，以及只在宿主编译的目录。

use moatargets::AARCH64;

/// 交叉编译目标：内核侧（softfloat，含加载器）与用户侧，取自 moatargets 的架构定义。
///
/// 每个目标都编译 [`HOST_ONLY_DIRS`] 以外的全部 crate；
/// 不属于该目标的代码由各 crate 的目标条件裁掉，从而同时检查目标条件边界本身。
pub(crate) const CROSS_TARGETS: &[&str] = &[AARCH64.kernel.triple, AARCH64.user.triple];

/// 只在宿主编译的 crate 所在目录：过程宏与宿主工具；交叉编译时排除。
pub(crate) const HOST_ONLY_DIRS: &[&str] = &["macros", "tools"];
