//! CPU 能力、镜像启用字段和用户态通告位。

use moa_types::repr_enum;

/// 用同一份目录定义能力枚举、配置字段和通告位。
macro_rules! capabilities {
    ($($(#[$doc:meta])* $name:ident($field:ident $(, hwcap = $bit:literal $(, $publish:ident)?)?),)*) => {
        repr_enum! {
            /// 用户态能力通告的位号。
            ///
            /// `HWCAP`、`HWCAP2` 和 `HWCAP3` 分别占据位图的前三个 `u64` 字。
            /// 每项在所在字内的位置与 [Linux AArch64 `HWCAP` 位定义]一致。
            ///
            /// [Linux AArch64 `HWCAP` 位定义]: https://github.com/torvalds/linux/blob/v7.0/arch/arm64/include/uapi/asm/hwcap.h
            pub enum HwCap: u8 {
                $($(#[doc = concat!("`", stringify!($name), "` 的通告位。")] $name = $bit,)?)*
            }
        }

        impl HwCap {
            /// 用户 ABI 中依次存放 `HWCAP`、`HWCAP2` 和 `HWCAP3` 的字数。
            pub const WORDS: usize = 3;

            /// 通告位在 `u64` 位图中的字下标。
            pub const fn word_index(self) -> usize {
                self.value() as usize / u64::BITS as usize
            }

            /// 通告位在所在字内的单比特掩码。
            pub const fn word_mask(self) -> u64 {
                1 << (self.value() as u32 % u64::BITS)
            }
        }

        /// 已登记的能力、勘误和缓解，登记不代表已实现。
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub enum Capability {
            $(
                $(#[$doc])*
                $name,
            )*
        }

        impl Capability {
            /// 按目录顺序列出的全部条目。
            pub const ALL: &[Self] = &[$(Self::$name,)*];

            /// 读取能力的通告位。在确认该能力对 `EL0` 可用后须通告此位。
            pub const fn hwcap(self) -> Option<HwCap> {
                match self { $(Self::$name => capabilities!(@hwcap $name $(, $bit)?),)* }
            }
        }

        /// 一个镜像启用的 CPU 能力、勘误和缓解。
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub struct CpuCap {
            $(
                #[doc = concat!("是否启用 `", stringify!($name), "`。")]
                pub $field: bool,
            )*
        }

        impl CpuCap {
            /// 所有条目均关闭的配置。
            pub const NONE: Self = Self { $($field: false,)* };

            /// 生成 Moana 用户 ABI 的能力位图，供本核启动校验和初始化完成后发布。
            /// 基础能力始终通告。其余条目须在目录中允许通告，并且已由本镜像启用。
            pub const fn user_hwcap(&self) -> [u64; HwCap::WORDS] {
                let mut words = [0; HwCap::WORDS];
                $($($(
                    if capabilities!(@publish $publish, self.$field) {
                        let hwcap = HwCap::$name;
                        words[hwcap.word_index()] |= hwcap.word_mask();
                    }
                )?)?)*
                words
            }

            /// 按能力目录顺序返回取值为 `true` 的 Rust 字段名。
            pub fn enabled_fields(&self) -> impl Iterator<Item = &'static str> {
                Capability::ALL.iter().filter_map(|capability| match capability {
                    $(Capability::$name => self.$field.then_some(stringify!($field)),)*
                })
            }
        }
    };
    (@hwcap $name:ident, $bit:literal) => { Some(HwCap::$name) };
    (@hwcap $name:ident) => { None };
    (@publish baseline, $enabled:expr) => { true };
    (@publish when_enabled, $enabled:expr) => { $enabled };
}

capabilities! {
    /// `AArch64` 用户态基础标量浮点能力，包括单精度、双精度运算及 `FPCR`/`FPSR`；
    /// 半精度和向量扩展单独定义。
    Fp(has_fp, hwcap = 0, baseline),
    /// `AArch64` 用户态 `Advanced` `SIMD`（`NEON`）能力，
    /// 使用 `V0`–`V31` 进行固定宽度的整数和浮点向量运算；`FP16`、`BF16`、
    /// 点积及 `SVE` 等扩展单独定义。
    Asimd(has_asimd, hwcap = 1, baseline),
    /// 通用计时器事件流：周期性产生可使 `WFE` 等待退出的事件；事件本身不投递定时器中断，
    /// 也不等同于调度器唤醒任务。
    Evtstrm(has_evtstrm, hwcap = 2, when_enabled),
    /// `AArch64` 用户态 `AES` 指令能力，提供 `AESE`、`AESD`、`AESMC`、`AESIMC` 等轮运算；
    /// 完整加解密算法由软件组织，`PMULL` 能力单独定义。
    Aes(has_aes, hwcap = 3, when_enabled),
    /// `AArch64` 用户态 64 位多项式无进位长乘法，提供 `PMULL`/`PMULL2` 的 64×64→128 位运算，
    /// 常用于 `GCM` 的 `GHASH` 等算法；不等同于普通整数乘法或 `AES` 轮运算。
    Pmull(has_pmull, hwcap = 4, when_enabled),
    /// `SHA`-1 指令
    Sha1(has_sha1, hwcap = 5, when_enabled),
    /// `SHA`-256 指令
    Sha2(has_sha2, hwcap = 6, when_enabled),
    /// `CRC32`/`CRC32C`
    Crc32(has_crc32, hwcap = 7, when_enabled),
    /// `LSE` 原子指令
    Atomics(has_atomics, hwcap = 8, when_enabled),
    /// `AArch64` 用户态标量半精度浮点算术。向量半精度算术由 `Asimdhp` 通告。
    Fphp(has_fphp, hwcap = 9, when_enabled),
    /// `AArch64` 用户态 `Advanced SIMD` 半精度浮点算术。
    Asimdhp(has_asimdhp, hwcap = 10, when_enabled),
    /// `SIMD` 舍入倍乘累加
    Asimdrdm(has_asimdrdm, hwcap = 12, when_enabled),
    /// `JavaScript` 语义浮点到整数转换
    Jscvt(has_jscvt, hwcap = 13),
    /// 复数浮点运算
    Fcma(has_fcma, hwcap = 14),
    /// `RCpc` `acquire` `load`
    Lrcpc(has_lrcpc, hwcap = 15, when_enabled),
    /// 清缓存至持久化点 `PoP`。
    Dcpop(has_dcpop, hwcap = 16, when_enabled),
    /// `SHA`-3 指令
    Sha3(has_sha3, hwcap = 17),
    /// `SM3` 哈希指令
    Sm3(has_sm3, hwcap = 18),
    /// `SM4` 分组密码指令
    Sm4(has_sm4, hwcap = 19),
    /// 整数点积
    Asimddp(has_asimddp, hwcap = 20, when_enabled),
    /// `SHA`-512 指令
    Sha512(has_sha512, hwcap = 21),
    /// 可伸缩向量基础
    Sve(has_sve, hwcap = 22),
    /// 半精度乘、单精度累加
    Asimdfhm(has_asimdfhm, hwcap = 23),
    /// 数据无关时序控制
    Dit(has_dit, hwcap = 24),
    /// 额外 `load`/`store` 原子性保证
    Uscat(has_uscat, hwcap = 25),
    /// 带立即数偏移的 `RCpc` `load`
    Ilrcpc(has_ilrcpc, hwcap = 26),
    /// 条件标志操作
    Flagm(has_flagm, hwcap = 27),
    /// 推测 `Store` `Bypass` 控制
    Ssbs(has_ssbs, hwcap = 28),
    /// 推测屏障指令
    Sb(has_sb, hwcap = 29),
    /// 地址指针认证
    Paca(has_paca, hwcap = 30),
    /// 通用指针认证
    Pacg(has_pacg, hwcap = 31),
    /// 受保护控制栈
    Gcs(has_gcs, hwcap = 32),
    /// 比较并分支
    Cmpbr(has_cmpbr, hwcap = 33),
    /// 浮点转换扩展
    Fprcvt(has_fprcvt, hwcap = 34),
    /// `FP8` 矩阵乘，单精度累加
    F8mm8(has_f8mm8, hwcap = 35),
    /// `FP8` 矩阵乘，半精度累加
    F8mm4(has_f8mm4, hwcap = 36),
    /// `SVE` 半精度矩阵乘
    SveF16mm(has_sve_f16mm, hwcap = 37),
    /// `SVE` 元素排列扩展
    SveEltperm(has_sve_eltperm, hwcap = 38),
    /// `SVE` 多向量 `AES`/`PMULL`
    SveAes2(has_sve_aes2, hwcap = 39),
    /// `SVE` `BF16` 缩放
    SveBfscale(has_sve_bfscale, hwcap = 40),
    /// `SVE` 2.2
    Sve2p2(has_sve2p2, hwcap = 41),
    /// `SME` 2.2
    Sme2p2(has_sme2p2, hwcap = 42),
    /// `SME` 流式位排列
    SmeSbitperm(has_sme_sbitperm, hwcap = 43),
    /// `SME` 流式 `AES`
    SmeAes(has_sme_aes, hwcap = 44),
    /// `SME` 流式指数近似
    SmeSfexpa(has_sme_sfexpa, hwcap = 45),
    /// `SME` 结构稀疏外积
    SmeStmop(has_sme_stmop, hwcap = 46),
    /// `SME` 四分之一 `tile` 外积
    SmeSmop4(has_sme_smop4, hwcap = 47),
    /// 清缓存至深持久化点 `PoDP`
    Dcpodp(has_dcpodp, hwcap = 64),
    /// `SVE` 2
    Sve2(has_sve2, hwcap = 65),
    /// `SVE` `AES`
    Sveaes(has_sveaes, hwcap = 66),
    /// `SVE` `PMULL128`
    Svepmull(has_svepmull, hwcap = 67),
    /// `SVE` 位排列
    Svebitperm(has_svebitperm, hwcap = 68),
    /// `SVE` `SHA`-3 辅助运算
    Svesha3(has_svesha3, hwcap = 69),
    /// `SVE` `SM4`
    Svesm4(has_svesm4, hwcap = 70),
    /// 更多条件标志操作
    Flagm2(has_flagm2, hwcap = 71),
    /// 按整数范围舍入浮点数
    Frint(has_frint, hwcap = 72),
    /// `SVE` 整数矩阵乘
    Svei8mm(has_svei8mm, hwcap = 73),
    /// `SVE` 单精度矩阵乘
    Svef32mm(has_svef32mm, hwcap = 74),
    /// `SVE` 双精度矩阵乘
    Svef64mm(has_svef64mm, hwcap = 75),
    /// `SVE` `BF16`
    Svebf16(has_svebf16, hwcap = 76),
    /// `SIMD` 整数矩阵乘
    I8mm(has_i8mm, hwcap = 77),
    /// 标量/`SIMD` `BF16`
    Bf16(has_bf16, hwcap = 78),
    /// 数据聚集提示屏障
    Dgh(has_dgh, hwcap = 79),
    /// `RNDR`/`RNDRRS` 硬件随机数
    Rng(has_rng, hwcap = 80),
    /// 间接分支目标约束
    Bti(has_bti, hwcap = 81),
    /// 内存标记及 `tag` `check`
    Mte(has_mte, hwcap = 82),
    /// 计时器增强与自同步读取
    Ecv(has_ecv, hwcap = 83),
    /// 替代浮点行为控制
    Afp(has_afp, hwcap = 84),
    /// 倒数估计精度增强
    Rpres(has_rpres, hwcap = 85),
    /// 增强 `MTE`、非对称检查模式
    Mte3(has_mte3, hwcap = 86),
    /// 流式向量与 `ZA` 矩阵状态
    Sme(has_sme, hwcap = 87),
    /// `SME` `INT16` 到 `INT64` 外积
    SmeI16i64(has_sme_i16i64, hwcap = 88),
    /// `SME` `FP64` 外积
    SmeF64f64(has_sme_f64f64, hwcap = 89),
    /// `SME` `INT8` 到 `INT32` 外积
    SmeI8i32(has_sme_i8i32, hwcap = 90),
    /// `SME` `FP16` 到 `FP32` 外积
    SmeF16f32(has_sme_f16f32, hwcap = 91),
    /// `SME` `BF16` 到 `FP32` 外积
    SmeB16f32(has_sme_b16f32, hwcap = 92),
    /// `SME` `FP32` 外积
    SmeF32f32(has_sme_f32f32, hwcap = 93),
    /// 流式模式中支持完整 `A64` 指令集
    SmeFa64(has_sme_fa64, hwcap = 94),
    /// 带超时的 `WFE`/`WFI`
    Wfxt(has_wfxt, hwcap = 95),
    /// 增强 `BF16` 运算语义
    Ebf16(has_ebf16, hwcap = 96),
    /// `SVE` 增强 `BF16` 运算语义
    SveEbf16(has_sve_ebf16, hwcap = 97),
    /// 常用短指令序列扩展
    Cssc(has_cssc, hwcap = 98),
    /// 范围预取
    Rprfm(has_rprfm, hwcap = 99),
    /// `SVE` 2.1
    Sve2p1(has_sve2p1, hwcap = 100),
    /// `SME` 2，含 `ZT0` 状态
    Sme2(has_sme2, hwcap = 101),
    /// `SME` 2.1
    Sme2p1(has_sme2p1, hwcap = 102),
    /// `SME` `INT16` 到 `INT32` 运算
    SmeI16i32(has_sme_i16i32, hwcap = 103),
    /// `SME` 二进制整数矩阵运算
    SmeBi32i32(has_sme_bi32i32, hwcap = 104),
    /// `SME` 非拓宽 `BF16` 运算
    SmeB16b16(has_sme_b16b16, hwcap = 105),
    /// `SME` 非拓宽 `FP16` 运算
    SmeF16f16(has_sme_f16f16, hwcap = 106),
    /// 硬件 `memcpy`/`memset` 序列
    Mops(has_mops, hwcap = 107),
    /// 提示一致分支
    Hbc(has_hbc, hwcap = 108),
    /// `SVE` 非拓宽 `BF16` 运算
    SveB16b16(has_sve_b16b16, hwcap = 109),
    /// 更多 `RCpc` `load`/`store`
    Lrcpc3(has_lrcpc3, hwcap = 110),
    /// 128 位原子操作扩展
    Lse128(has_lse128, hwcap = 111),
    /// 浮点模式寄存器
    Fpmr(has_fpmr, hwcap = 112),
    /// `SIMD` 查找表运算
    Lut(has_lut, hwcap = 113),
    /// 浮点绝对值 `min`/`max`
    Faminmax(has_faminmax, hwcap = 114),
    /// `FP8` 转换
    F8cvt(has_f8cvt, hwcap = 115),
    /// `FP8` 乘加
    F8fma(has_f8fma, hwcap = 116),
    /// `FP8` 四路点积
    F8dp4(has_f8dp4, hwcap = 117),
    /// `FP8` 两路点积
    F8dp2(has_f8dp2, hwcap = 118),
    /// `FP8` `E4M3` 格式能力
    F8e4m3(has_f8e4m3, hwcap = 119),
    /// `FP8` `E5M2` 格式能力
    F8e5m2(has_f8e5m2, hwcap = 120),
    /// `SME` 查表扩展
    SmeLutv2(has_sme_lutv2, hwcap = 121),
    /// `SME` `FP8` 到 `FP16` 外积
    SmeF8f16(has_sme_f8f16, hwcap = 122),
    /// `SME` `FP8` 到 `FP32` 外积
    SmeF8f32(has_sme_f8f32, hwcap = 123),
    /// 流式 `SVE` `FP8` 乘加
    SmeSf8fma(has_sme_sf8fma, hwcap = 124),
    /// 流式 `SVE` `FP8` 四路点积
    SmeSf8dp4(has_sme_sf8dp4, hwcap = 125),
    /// 流式 `SVE` `FP8` 两路点积
    SmeSf8dp2(has_sme_sf8dp2, hwcap = 126),
    /// `Stage`-1 权限覆盖
    Poe(has_poe, hwcap = 127),
    /// `MTE` 异常的有效 `FAR` 信息
    MteFar(has_mte_far, hwcap = 128),
    /// 仅 `store` 的 `MTE` 检查模式
    MteStoreOnly(has_mte_store_only, hwcap = 129),
    /// 浮点原子操作
    Lsfe(has_lsfe, hwcap = 130),
    /// 64 字节原子 `load`/`store`
    Ls64(has_ls64, hwcap = 131),
    /// 活动监控计数器
    Amu(has_amu),
    /// `TLBI` 的翻译级别提示
    Ttl(has_ttl),
    /// `I`/`D` 一致性无需显式 `I`-`cache` `invalidate`
    CacheDic(has_cache_dic),
    /// `I`/`D` 一致性无需显式 `D`-`cache` `clean` 到 `PoU`
    CacheIdc(has_cache_idc),
    /// 共享翻译条目
    Cnp(has_cnp),
    /// 禁止 `EL0` 对部分地址空间翻译
    E0pd(has_e0pd),
    /// 增强 `PAN`
    Epan(has_epan),
    /// 特权态访问用户映射保护
    Pan(has_pan),
    /// `GICv3` `CPU` `interface`
    Gicv3(has_gicv3),
    /// `GICv5` `CPU` `interface`
    Gicv5(has_gicv5),
    /// `GICv3` 提供本核中断优先级门槛 `ICC_PMR_EL1`。
    /// Moana 的 IRQ 使用相同优先级，内核通过 `DAIF.I` 屏蔽 IRQ。
    GicPrioMasking(has_gic_prio_masking),
    /// `PMHE=0` 时放宽 PMR 门槛无需专用的全系统屏障。
    /// Moana 通过 `DAIF.I` 屏蔽 IRQ，现有路径无需单独优化。
    GicRelaxedSync(has_gic_relaxed_sync),
    /// 52 位地址及新页表编码
    Lpa2(has_lpa2),
    /// 52 位虚拟地址
    Va52(has_va52),
    /// 带状态返回的 64 字节 `store`
    Ls64V(has_ls64_v),
    /// 可放宽 `BBM` 且不产生 `TLB` `conflict` `abort`
    Bbml2Noabort(has_bbml2_noabort),
    /// `CPU` 性能计数器
    Pmuv3(has_pmuv3),
    /// `Stage`-1 权限间接表
    S1pie(has_s1pie),
    /// 第二组系统控制寄存器
    Sctlr2(has_sctlr2),
    /// 可靠性、可用性与维护扩展
    Ras(has_ras),
    /// `RAS` 1.1 细分语义
    Rasv1p1(has_rasv1p1),
    /// 第二组翻译控制寄存器
    Tcr2(has_tcr2),
    /// 控制 `EL0` 实现定义访问的陷入
    Tidcp1(has_tidcp1),
    /// 范围 `TLB` 无效化
    TlbRange(has_tlb_range),
    /// 硬件更新 `table` `descriptor` 访问位
    Haft(has_haft),
    /// 硬件脏位更新（`HD`/`DBM`），与硬件访问位 `HA` 分开选择
    HwDbm(has_hw_dbm),
    /// 缓存行大小、索引类型与异构差异
    CacheGeometry(has_cache_geometry),
    /// 内存分区与监控
    Mpam(has_mpam),
    /// `EL0` 运行时隔离内核映射
    Kpti(has_kpti),
    /// 硬件访问位更新（`TCR.HA`）
    HwAf(has_hw_af),
    /// `HAFDBS` 报未实现，但 `TCR` 的 `HA`/`HD` 不遵守 `RES0`；
    /// 隐藏实现还可能在 `PTE` 失效后更新 `A`/`D`，需要 `EL1` 明确清零并核验固件契约。
    ErratumAmpereErratumAc03Cpu38(has_erratum_ampere_erratum_ac03_cpu38),
    /// 写事务等待接收读数据，而 `CPU` 又因无法接收写而停止读通道，形成循环等待并死锁。
    Erratum826319(has_erratum826319),
    /// `clean` 行驱逐与同地址事务重叠，互连重排后可能破坏数据。
    Erratum827319(has_erratum827319),
    /// `store`/写预取与其他 `cluster` 同地址缓存维护并发，
    /// `CleanShared` 后的干净行可能仍被错误标为 `dirty`。
    Erratum824069(has_erratum824069),
    /// `load`/`store`-`exclusive` 序列与其他 `cluster` 同地址缓存维护并发，可能破坏数据。
    Erratum819472(has_erratum819472),
    /// 对 `Write`-`Back` 内存的 `exclusive` 访问与 `Device` `load` 混合时可能死锁。
    Erratum832075(has_erratum832075),
    /// 特定 `ADRP` 指令序列可能计算出错误地址；必须在最终布局确定后由链接器扫描并修复。
    Erratum843419(has_erratum843419),
    /// 不经过 `break`-`before`-`make` 更新 `DBM`/`AP` 时，硬件 `dirty` 更新可能使用错误状态。
    Erratum1024718(has_erratum1024718),
    /// Cortex-A55 的地址翻译勘误。
    Erratum1530923(has_erratum1530923),
    /// 一个核执行 `BBM`、另一核仍访问同一页时，`TLBI` 完成不保证旧访问完成，
    /// 可能写入已经解除映射的页。
    Erratum2441007(has_erratum2441007),
    /// 改映射时 `TLBI`+`DSB` 可能早于旧翻译的读被其他观察者看到而完成，
    /// 造成 `read`-`after`-`read` 顺序违反。
    Erratum1286807(has_erratum1286807),
    /// 单步 `SVC` 后在处理器中关闭单步，可能阻止后续中断识别；`EL1` 调试的具体触发条件仍需核验。
    Erratum1463225(has_erratum1463225),
    /// 跨核修改代码后可能执行旧指令。必须避免用户依据 `DIC` 省略所需缓存维护，
    /// 单纯修改内核 `flush` 路径不足。
    Erratum1542419(has_erratum1542419),
    /// `Non`-`cacheable`/`Device` `load`、`exclusive` 与 `PAR_EL1` 访问相互作用可能死锁；
    /// 软件部分要求 `PAR` 读前后 `DMB` `SY`。
    Erratum1508412(has_erratum1508412),
    /// 硬件更新页表脏位时可能不遵守架构排序规则，必须禁用受影响的 `HD`/`DBM`。
    Erratum2051678(has_erratum2051678),
    /// 共享 `NEON` 资源时 `BF16` 计算可能出错。禁止受影响的代码生成及手写指令，
    /// 仅隐藏用户能力位不能阻止执行。
    Erratum2658417(has_erratum2658417),
    /// 并发页表更新与内存访问期间，`TLBI` 完成与旧访问完成的顺序存在缺陷。
    Erratum2441009(has_erratum2441009),
    /// `AMU` 常速计数器可能错误递增，用它估算频率或调度容量会得到错误结果。
    Erratum2457168(has_erratum2457168),
    /// 执行权限更新与取指并发时，异常报告的 `ESR`/`FAR` 可能损坏，
    /// 须采用更严格的 `BBM`/`TLBI` 流程。
    Erratum2645198(has_erratum2645198),
    /// 推测的非特权 `load` 可能使用特权翻译，泄漏特权数据；需覆盖每条返回 `EL0` 的路径。
    Erratum2966298(has_erratum2966298),
    /// 推测非特权 `load` 的权限/翻译行为可能泄漏内核数据；采用受影响 `CPU` 要求的 `EL0` 返回规避。
    Erratum3117295(has_erratum3117295),
    /// `MSR` `SSBS` 不完全自同步，紧随其后的指令可能仍受旧推测状态影响；
    /// 必须在要求位置加 `SB` 或 `ISB`。
    Erratum3194386(has_erratum3194386),
    /// `CMO` 可能在非一致代理可见之前报告完成，设备交接可能看到旧数据或丢失更新。
    Erratum4311569(has_erratum4311569),
    /// 22375 限制 `ITS` 表只能采用 8 `MiB` 尺寸；24313 要忽略硬件报告的 `memory` `access` `type`。
    /// 相信通用 `TYPER`/`BASER` 字段会配置出不受支持的表。
    ErratumCaviumErratum22375(has_erratum_cavium_erratum22375),
    /// 跨节点 `IO` 与 `collection`/`CPU` 映射可能让 `ITS` `SYNC` 挂起，
    /// 不能仅按通用路由方式发同步命令。
    ErratumCaviumErratum23144(has_erratum_cavium_erratum23144),
    /// `ICC_IAR1_EL1` 读取前后缺少所需同步；另有已去激活中断重新被呈现给 `CPU` `interface` 的问题，
    /// 须同时处理确认序列和伪中断。
    ErratumCaviumErratum23154(has_erratum_cavium_erratum23154),
    /// 广播 `TLBI` 可能破坏 `I`-`cache` 状态，使后续取指错误；需按规定序列维护指令缓存。
    ErratumCaviumErratum27456(has_erratum_cavium_erratum27456),
    /// `TTBR` 更新与对应 `context` `synchronization` 之间，
    /// `load`/`store`/`PRFM` 可能向同核心任意硬件线程递送伪 `Data` `Abort`。
    ErratumCaviumTx2Erratum219(has_erratum_cavium_tx2_erratum219),
    /// `NFD0`/`NFD1` 为 1 时的特定访存翻译可能产生 `DFSC`=0`b111111` 的未定义 `Data` `Abort`，
    /// 须清除相关控制位。
    ErratumFujitsuErratum010001(has_erratum_fujitsu_erratum010001),
    /// `TLB`/`walk` `cache` 可能缓存错误 `ASID`。
    /// `Linux` 在 `KPTI` `entry` `trampoline` 中清除相关 `walk`-`cache` 翻译；
    /// `Moana` 必须按自己的 `TTBR`/`ASID` 布局核验触发窗口。
    ErratumQcomFalkorErratum1003(has_erratum_qcom_falkor_erratum1003),
    /// `TLBI` `xxIS` 后的 `DSB` 可能过早完成，必须按规避序列再次执行 `TLBI` 与完成屏障。
    ErratumQcomFalkorErratum1009(has_erratum_qcom_falkor_erratum1009),
    /// `GITS_TYPER.ITT_Entry_size` 错报 8 字节（0`x7`），实际需要 16 字节（0`xf`）；
    /// 按报告值分配会使 `ITT` 布局错误。
    ErratumQcomQdf2400Erratum0065(has_erratum_qcom_qdf2400_erratum0065),
    /// `MMU` 关闭过渡期间可能从错误位置推测取指，必须在规定位置插入 `ISB`。
    ErratumQcomFalkorErratumE1041(has_erratum_qcom_falkor_erratum_e1041),
    /// 该实现的 `CnP` 语义与通用内核假设不兼容，即使 `ID` 宣告支持也不能启用通用 `CnP`。
    ErratumNvidiaCarmelCnpErratum(has_erratum_nvidia_carmel_cnp_erratum),
    /// `GIC` 的 `AXI` 只能访问 32 位物理地址，放在 4 `GiB` 以上的 `ITS`/`LPI` 表不可达；
    /// 不是整个 `CPU` 不能使用高内存。
    ErratumRockchipErratum3568002(has_erratum_rockchip_erratum3568002),
    /// `SoC` 没有为 `GIC` 提供 `ACE`/`ACE`-`lite`，
    /// `IP` 自身支持的 `shareability` 不能在该集成上使用；
    /// 须非共享表配置及显式缓存维护。
    ErratumRockchipErratum3588001(has_erratum_rockchip_erratum3588001),
    /// `CVE-2025-10263` 的跨核地址翻译勘误。
    ErratumCve202510263(has_erratum_cve202510263),
    /// 通用计数器可能返回错误值，破坏单调时间和 `deadline`；连续双读相等才接受结果，
    /// 重试耗尽不能当作有效读数。
    ErratumFslErratumA008585(has_erratum_fsl_erratum_a008585),
    /// 计数器可能返回异常值；连续读值之差小于 32 时才接受，内核与用户直读路径必须采用一致规则。
    ErratumHisiliconErratum161010101(has_erratum_hisilicon_erratum161010101),
    /// 计数器 `bit32` 翻转附近读取 `CNTVCT`/`CNTPCT` 可能得到错误组合值，使时间跳变并影响超时。
    Erratum858921(has_erratum858921),
    /// 计数器 `bit10` 或更高位翻转时低位不确定，读值可能向前或向后跳变；
    /// 须过滤低位异常模式并有界重读。
    ErratumSun50iErratumUnknown1(has_erratum_sun50i_erratum_unknown1),
    /// `next`-`page` `prefetcher` 存在多个已知缺陷；
    /// 禁用每个 `context` `bank` 的 `CPRE` 后必须读回验证，不能忽略安全固件阻止寄存器修改的情况。
    ErratumArmSmmuMmu500CpreErrata(has_erratum_arm_smmu_mmu500_cpre_errata),
    /// 报告为 `Unrecoverable` 的 `SError` 实际应按 `Uncontainable` 处理，
    /// 不能继续执行或把它当成普通可隔离错误。
    ErratumN11349291(has_erratum_n11349291),
    /// 依赖 `SMMU` `SEV` 完成通知可能无法可靠唤醒/观察完成，必须禁用该能力并使用有界完成协议。
    ErratumMmu6001076982(has_erratum_mmu6001076982),
    /// 广播维护和命令队列同步存在缺陷，`Linux` 禁用 `BTM` 并强制 `CMDQ` 同步；
    /// 省略这些约束可能使设备继续使用过期翻译。
    ErratumMmu7002812531(has_erratum_mmu7002812531),
    /// 跨核路由的 `SPI`/`ESPI` 按通用 `CPU`-`interface` 方式去激活可能错误，
    /// 需在匹配场景使用 `distributor` `ICACTIVER` 和规定屏障。
    ErratumGic7002941627(has_erratum_gic7002941627),
    /// 读取保留 `GIC` 寄存器会产生同步 `External` `Abort`，不能把未知寄存器当作读零；
    /// 应避免 `GICD_TYPER2` 读取。
    ErratumCavium38539(has_erratum_cavium38539),
    /// 不同 `SMMU` 之间 `ASID`/`VMID` 不能重用同一编号，需全系统唯一分配，
    /// 否则设备地址空间隔离可能被破坏。
    ErratumCavium27704(has_erratum_cavium27704),
    /// 平台可能采用共享 `IRQ` 承载多个 `SMMU` 中断来源。应按实际连接处理所有来源；
    /// 不能仅凭登记编号就开启推测的实现。
    ErratumTx274(has_erratum_tx274),
    /// 存在第二页寄存器空间不可用的实现，须按平台约束避开 `page1`；
    /// 不能把尚未证实的编号映射作为可执行配置。
    ErratumTx2126(has_erratum_tx2126),
    /// 互连不支持要求的 64 位寄存器访问，必须拆分访问并使用兼容页表格式；
    /// 直接通用 `readq`/`writeq` 可能不正确。
    ErratumMmu500582743(has_erratum_mmu500582743),
    /// 部分 `distributor` 访问需要按中断所属芯片路由到 `GICD` `alias`，
    /// 使用统一 `base` 会访问错误实例。
    ErratumT241Fabric4(has_erratum_t241_fabric4),
    /// `SMMU` 配置预取命令有缺陷，应跳过预取而保留实际配置、失效与完成同步；
    /// 预取不能作为正确性前提。
    ErratumHisi161010701(has_erratum_hisi161010701),
    /// `GICD_TYPER` 错报 `ESPI`/相邻保留位，驱动可能尝试管理不存在的中断，需修正能力解码。
    ErratumHisi161010803(has_erratum_hisi161010803),
    /// 事件计数器写入不可靠，不能用写初值方案统计；需只读差值/回卷处理，并配合 `HARDEN_DISABLE`。
    ErratumHisi162001800(has_erratum_hisi162001800),
    /// `PMU` `disable` 有时不能真正停止计数器，导致错误统计或残留中断；需强制禁用计数器的完整序列。
    ErratumHisi162001900(has_erratum_hisi162001900),
    /// `GIC` 使用的 `affinity` 层级编码与通用 `MPIDR` 映射不同，
    /// 直接通用编码可能把 `SGI`/`SPI` 发往错误 `CPU`。
    ErratumAsr8601001(has_erratum_asr8601001),
    /// `GIC` 安全状态集成不符合通用安全性假设，`Group0`/优先级屏蔽不能照常处理；
    /// 需结合实际固件权限选择正确路径。
    ErratumRk3399Gic(has_erratum_rk3399_gic),
    /// 特定访存与 64 位整数 `multiply`-`accumulate` 序列可能产生错误结果，
    /// `LLVM` 通过调整机器指令序列规避。
    ErratumA53835769(has_erratum_a53835769),
    /// `Spectre`-`v1`：攻击者利用错误的条件分支预测绕过边界检查，
    /// 通过推测访问及缓存等侧信道泄漏数据。
    MitigationV1(has_mitigation_v1),
    /// `Spectre`-`v2`：攻击者训练间接分支预测，使受害者推测跳转到泄漏数据的指令序列。
    MitigationV2(has_mitigation_v2),
    /// `Spectre`-`v3a`：推测读取本无权访问的系统寄存器，通过侧信道泄漏其中的信息，
    /// 例如特权向量地址。
    MitigationV3a(has_mitigation_v3a),
    /// `Spectre`-`v4`：加载在较早存储的地址尚未解析时推测越过该存储，使用旧值并可能泄漏敏感数据。
    MitigationV4(has_mitigation_v4),
    /// `Spectre`-`BHB`：攻击者操纵分支历史，
    /// 使受害者在跨信任边界后发生可用于泄漏数据的错误分支预测。
    MitigationBhb(has_mitigation_bhb),
    /// `SLS`（`Straight`-`line` `speculation`）：`CPU` 在部分无条件控制转移后，
    /// 沿其后的顺序地址推测执行本不应执行的指令。
    MitigationSls(has_mitigation_sls),
}
