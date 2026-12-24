//! CPU capabilities, image configuration fields and bits advertised to user space.

use moa_types::repr_enum;

/// Define capability enums, configuration fields and advertised bits from a single catalog.
macro_rules! capabilities {
    ($($(#[$doc:meta])* $name:ident($field:ident $(, hwcap = $bit:literal $(, $publish:ident)?)?),)*) => {
        repr_enum! {
            /// Bit number of a capability advertised to user space.
            ///
            /// The `HWCAP`, `HWCAP2`, and `HWCAP3` fields occupy the first three `u64` words of the
            /// bitmap. Each position within the word corresponds to the [Linux `AArch64`
            /// `HWCAP` bit definitions].
            ///
            /// [Linux AArch64 `HWCAP` bit definitions]: https://github.com/torvalds/linux/blob/v7.0/arch/arm64/include/uapi/asm/hwcap.h
            pub enum HwCap: u8 {
                $($(#[doc = concat!("Bit advertising `", stringify!($name), "`.")] $name = $bit,)?)*
            }
        }

        impl HwCap {
            /// Number of words holding `HWCAP`, `HWCAP2` and `HWCAP3` in
            /// that order in the user ABI.
            pub const WORDS: usize = 3;

            /// Word index of the advertised bit in the `u64` bitmap.
            pub const fn word_index(self) -> usize {
                self.value() as usize / u64::BITS as usize
            }

            /// Mask for the advertised bit within its word.
            pub const fn word_mask(self) -> u64 {
                1 << (self.value() as u32 % u64::BITS)
            }
        }

        /// Registered capabilities, errata and mitigations. Registration alone does
        /// not imply implementation.
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub enum Capability {
            $(
                $(#[$doc])*
                $name,
            )*
        }

        impl Capability {
            /// All entries in catalog order.
            pub const ALL: &[Self] = &[$(Self::$name,)*];

            /// Return the bit to advertise once this capability is confirmed available to EL0.
            pub const fn hwcap(self) -> Option<HwCap> {
                match self { $(Self::$name => capabilities!(@hwcap $name $(, $bit)?),)* }
            }
        }

        /// CPU capabilities, errata and mitigations enabled for an image.
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub struct CpuCap {
            $(
                #[doc = concat!("Whether `", stringify!($name), "` is enabled.")]
                pub $field: bool,
            )*
        }

        impl CpuCap {
            /// Configuration where all entries are disabled.
            pub const NONE: Self = Self { $($field: false,)* };

            /// Build the Moana user ABI capability bitmap for publication after this core completes
            /// boot checks and initialization.
            /// Always advertise baseline capabilities. Other entries must be eligible for
            /// advertisement in the catalog and enabled in this image.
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

            /// Return the names of Rust fields set to `true` in capability catalog order.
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
    /// `AArch64` user-space baseline scalar floating-point capabilities, including single- and
    /// double-precision operations and `FPCR`/`FPSR`. Half-precision and vector extensions are
    /// defined separately.
    Fp(has_fp, hwcap = 0, baseline),
    /// `AArch64` user-space Advanced SIMD (NEON) capabilities, using `V0`–`V31` for fixed-width
    /// integer and floating-point vector operations. Extended features such as `FP16`, `BF16`, dot
    /// products, and `SVE` are defined separately.
    Asimd(has_asimd, hwcap = 1, baseline),
    /// The generic timer event stream periodically generates events that can end a `WFE` wait.
    /// These events neither deliver a timer interrupt nor wake a task through the scheduler.
    Evtstrm(has_evtstrm, hwcap = 2, when_enabled),
    /// `AArch64` user-space `AES` instruction capability, providing round operations via `AESE`,
    /// `AESD`, `AESMC`, and `AESIMC`. Software combines these rounds into a complete
    /// cipher. Check `PMULL` separately.
    Aes(has_aes, hwcap = 3, when_enabled),
    /// `AArch64` user-space 64-bit polynomial multiplication without carry, providing 64×64→128-bit
    /// operations via `PMULL`/`PMULL2`. Commonly used in algorithms like `GCM`'s `GHASH`. Not
    /// equivalent to regular integer multiplication or `AES` round operations.
    Pmull(has_pmull, hwcap = 4, when_enabled),
    /// SHA-1 instructions
    Sha1(has_sha1, hwcap = 5, when_enabled),
    /// SHA-256 instructions
    Sha2(has_sha2, hwcap = 6, when_enabled),
    /// `CRC32`/`CRC32C`
    Crc32(has_crc32, hwcap = 7, when_enabled),
    /// `LSE` atomic instructions
    Atomics(has_atomics, hwcap = 8, when_enabled),
    /// `AArch64` user-space scalar half-precision floating-point arithmetic. Vector half-precision
    /// arithmetic has a separate capability, `Asimdhp`.
    Fphp(has_fphp, hwcap = 9, when_enabled),
    /// `AArch64` user-space Advanced SIMD half-precision floating-point arithmetic.
    Asimdhp(has_asimdhp, hwcap = 10, when_enabled),
    /// SIMD rounded multiply-accumulate
    Asimdrdm(has_asimdrdm, hwcap = 12, when_enabled),
    /// `JavaScript` semantic float-to-integer conversion
    Jscvt(has_jscvt, hwcap = 13),
    /// Complex floating-point arithmetic
    Fcma(has_fcma, hwcap = 14),
    /// `RCpc` acquire load
    Lrcpc(has_lrcpc, hwcap = 15, when_enabled),
    /// Clean data cache lines to the Point of Persistence (`PoP`).
    Dcpop(has_dcpop, hwcap = 16, when_enabled),
    /// SHA-3 instructions
    Sha3(has_sha3, hwcap = 17),
    /// `SM3` hash instruction
    Sm3(has_sm3, hwcap = 18),
    /// `SM4` group cipher instruction
    Sm4(has_sm4, hwcap = 19),
    /// Integer dot product
    Asimddp(has_asimddp, hwcap = 20, when_enabled),
    /// `SHA`-512 instruction
    Sha512(has_sha512, hwcap = 21),
    /// Scalable Vector Base
    Sve(has_sve, hwcap = 22),
    /// Half-precision multiply, single-precision accumulate
    Asimdfhm(has_asimdfhm, hwcap = 23),
    /// Data-independent timing control
    Dit(has_dit, hwcap = 24),
    /// Additional `load`/`store` atomicity guarantees
    Uscat(has_uscat, hwcap = 25),
    /// `RCpc` load with immediate offset
    Ilrcpc(has_ilrcpc, hwcap = 26),
    /// Condition flag operations
    Flagm(has_flagm, hwcap = 27),
    /// Speculative Store Bypass control
    Ssbs(has_ssbs, hwcap = 28),
    /// Speculation barrier instruction
    Sb(has_sb, hwcap = 29),
    /// Address Pointer Authentication
    Paca(has_paca, hwcap = 30),
    /// Generic pointer authentication
    Pacg(has_pacg, hwcap = 31),
    /// Protected control stack
    Gcs(has_gcs, hwcap = 32),
    /// Compare and branch
    Cmpbr(has_cmpbr, hwcap = 33),
    /// Floating-point conversion extension
    Fprcvt(has_fprcvt, hwcap = 34),
    /// `FP8` matrix multiplication, single-precision accumulation
    F8mm8(has_f8mm8, hwcap = 35),
    /// `FP8` matrix multiplication, half-precision accumulation
    F8mm4(has_f8mm4, hwcap = 36),
    /// `SVE` half-precision matrix multiplication
    SveF16mm(has_sve_f16mm, hwcap = 37),
    /// `SVE` element rearrange extension
    SveEltperm(has_sve_eltperm, hwcap = 38),
    /// `SVE` multi-vector `AES`/`PMULL`
    SveAes2(has_sve_aes2, hwcap = 39),
    /// `SVE` `BF16` scaling
    SveBfscale(has_sve_bfscale, hwcap = 40),
    /// `SVE` 2.2
    Sve2p2(has_sve2p2, hwcap = 41),
    /// `SME` 2.2
    Sme2p2(has_sme2p2, hwcap = 42),
    /// `SME` stream-based bit permutation
    SmeSbitperm(has_sme_sbitperm, hwcap = 43),
    /// `SME`: Stream `AES`
    SmeAes(has_sme_aes, hwcap = 44),
    /// `SME`: Stream-based Exponential Approximation
    SmeSfexpa(has_sme_sfexpa, hwcap = 45),
    /// `SME` structure sparse outer product
    SmeStmop(has_sme_stmop, hwcap = 46),
    /// `SME` quarter-`tile` outer product
    SmeSmop4(has_sme_smop4, hwcap = 47),
    /// Flush cache to deep persistent point `PoDP`
    Dcpodp(has_dcpodp, hwcap = 64),
    /// `SVE` 2
    Sve2(has_sve2, hwcap = 65),
    /// SVE AES
    Sveaes(has_sveaes, hwcap = 66),
    /// `SVE` `PMULL128`
    Svepmull(has_svepmull, hwcap = 67),
    /// `SVE` bit ordering
    Svebitperm(has_svebitperm, hwcap = 68),
    /// SVE SHA-3 auxiliary operations
    Svesha3(has_svesha3, hwcap = 69),
    /// `SVE` `SM4`
    Svesm4(has_svesm4, hwcap = 70),
    /// More condition flag operations
    Flagm2(has_flagm2, hwcap = 71),
    /// Round floating-point values to an integer within a specified range
    Frint(has_frint, hwcap = 72),
    /// `SVE` integer matrix multiplication
    Svei8mm(has_svei8mm, hwcap = 73),
    /// `SVE` single-precision matrix multiplication
    Svef32mm(has_svef32mm, hwcap = 74),
    /// `SVE` scalar double-precision matrix multiplication
    Svef64mm(has_svef64mm, hwcap = 75),
    /// `SVE` `BF16`
    Svebf16(has_svebf16, hwcap = 76),
    /// SIMD integer matrix multiplication
    I8mm(has_i8mm, hwcap = 77),
    /// Scalar/SIMD `BF16`
    Bf16(has_bf16, hwcap = 78),
    /// Data aggregation hint barrier
    Dgh(has_dgh, hwcap = 79),
    /// `RNDR`/`RNDRRS` hardware random numbers
    Rng(has_rng, hwcap = 80),
    /// Indirect branch target constraint
    Bti(has_bti, hwcap = 81),
    /// Memory tagging and tag checking
    Mte(has_mte, hwcap = 82),
    /// Timer enhancements and self-synchronized read operations
    Ecv(has_ecv, hwcap = 83),
    /// Alternative floating-point behavior control
    Afp(has_afp, hwcap = 84),
    /// Enhanced reciprocal estimate precision
    Rpres(has_rpres, hwcap = 85),
    /// Enhance `MTE`, asymmetric check mode
    Mte3(has_mte3, hwcap = 86),
    /// Streaming vectors and `ZA` matrix state
    Sme(has_sme, hwcap = 87),
    /// `SME` `INT16` to `INT64` outer product
    SmeI16i64(has_sme_i16i64, hwcap = 88),
    /// `SME` `FP64` outer product
    SmeF64f64(has_sme_f64f64, hwcap = 89),
    /// `SME` `INT8` to `INT32` outer product
    SmeI8i32(has_sme_i8i32, hwcap = 90),
    /// `SME` `FP16` to `FP32` outer product
    SmeF16f32(has_sme_f16f32, hwcap = 91),
    /// `SME` `BF16` to `FP32` outer product
    SmeB16f32(has_sme_b16f32, hwcap = 92),
    /// `SME` `FP32` outer product
    SmeF32f32(has_sme_f32f32, hwcap = 93),
    /// Supports full `A64` instruction set in streaming mode.
    SmeFa64(has_sme_fa64, hwcap = 94),
    /// Timeout-aware `WFE`/`WFI`
    Wfxt(has_wfxt, hwcap = 95),
    /// Enhance `BF16` operation semantics
    Ebf16(has_ebf16, hwcap = 96),
    /// `SVE` enhances `BF16` operation semantics
    SveEbf16(has_sve_ebf16, hwcap = 97),
    /// Commonly used short instruction sequence extension
    Cssc(has_cssc, hwcap = 98),
    /// Range prefetching
    Rprfm(has_rprfm, hwcap = 99),
    /// `SVE` 2.1
    Sve2p1(has_sve2p1, hwcap = 100),
    /// `SME` 2, with `ZT0` state
    Sme2(has_sme2, hwcap = 101),
    /// `SME` 2.1
    Sme2p1(has_sme2p1, hwcap = 102),
    /// `SME` `INT16` to `INT32` operation
    SmeI16i32(has_sme_i16i32, hwcap = 103),
    /// `SME` binary integer matrix operations
    SmeBi32i32(has_sme_bi32i32, hwcap = 104),
    /// `SME`: Non-expanding `BF16` operations
    SmeB16b16(has_sme_b16b16, hwcap = 105),
    /// `SME`: Non-expanding `FP16` operations
    SmeF16f16(has_sme_f16f16, hwcap = 106),
    /// Hardware `memcpy`/`memset` sequence
    Mops(has_mops, hwcap = 107),
    /// Prompt consistent branch
    Hbc(has_hbc, hwcap = 108),
    /// `SVE` non-expanded `BF16` operations
    SveB16b16(has_sve_b16b16, hwcap = 109),
    /// More `RCpc` load/`store`
    Lrcpc3(has_lrcpc3, hwcap = 110),
    /// 128-bit atomic operation extension
    Lse128(has_lse128, hwcap = 111),
    /// Floating-point mode registers
    Fpmr(has_fpmr, hwcap = 112),
    /// SIMD lookup table operations
    Lut(has_lut, hwcap = 113),
    /// Floating-point absolute value `min`/`max`
    Faminmax(has_faminmax, hwcap = 114),
    /// `FP8` conversion
    F8cvt(has_f8cvt, hwcap = 115),
    /// `FP8` multiply-accumulate
    F8fma(has_f8fma, hwcap = 116),
    /// `FP8` four-way dot product
    F8dp4(has_f8dp4, hwcap = 117),
    /// `FP8` two-path dot product
    F8dp2(has_f8dp2, hwcap = 118),
    /// Support for the `FP8` `E4M3` format
    F8e4m3(has_f8e4m3, hwcap = 119),
    /// Support for the `FP8` `E5M2` format
    F8e5m2(has_f8e5m2, hwcap = 120),
    /// `SME` lookup extension
    SmeLutv2(has_sme_lutv2, hwcap = 121),
    /// `SME` `FP8` to `FP16` outer product
    SmeF8f16(has_sme_f8f16, hwcap = 122),
    /// `SME` `FP8` to `FP32` outer product
    SmeF8f32(has_sme_f8f32, hwcap = 123),
    /// Streaming SVE FP8 multiply-accumulate
    SmeSf8fma(has_sme_sf8fma, hwcap = 124),
    /// Streaming SVE FP8 four-way dot product
    SmeSf8dp4(has_sme_sf8dp4, hwcap = 125),
    /// Streaming SVE FP8 two-way dot product
    SmeSf8dp2(has_sme_sf8dp2, hwcap = 126),
    /// `Stage`-1 privilege escalation
    Poe(has_poe, hwcap = 127),
    /// `MTE` exception's valid `FAR` information
    MteFar(has_mte_far, hwcap = 128),
    /// Store-only MTE checks
    MteStoreOnly(has_mte_store_only, hwcap = 129),
    /// Floating-point atomic operations
    Lsfe(has_lsfe, hwcap = 130),
    /// 64-byte atomic `load`/`store`
    Ls64(has_ls64, hwcap = 131),
    /// Activity monitoring counter
    Amu(has_amu),
    /// Translation level hint for `TLBI`
    Ttl(has_ttl),
    /// `I`/`D` consistency does not require explicit instruction cache `invalidate`.
    CacheDic(has_cache_dic),
    /// `I`/`D` consistency does not require explicit data cache `clean` to `PoU`.
    CacheIdc(has_cache_idc),
    /// Shared translation entry
    Cnp(has_cnp),
    /// Prohibit EL0 from translating part of the address space
    E0pd(has_e0pd),
    /// Enhance `PAN`
    Epan(has_epan),
    /// Privileged state access to user mapping protection
    Pan(has_pan),
    /// `GICv3` CPU `interface`
    Gicv3(has_gicv3),
    /// `GICv5` CPU `interface`
    Gicv5(has_gicv5),
    /// The `GICv3` provides the interrupt priority threshold `ICC_PMR_EL1` for this core.
    /// Moana's IRQ uses the same priority. The kernel masks the IRQ via `DAIF.I`.
    GicPrioMasking(has_gic_prio_masking),
    /// When `PMHE=0`, the PMR threshold relaxation does not require a dedicated full-system
    /// barrier.
    /// Moana masks IRQ via `DAIF.I`. Existing path does not require separate optimization.
    GicRelaxedSync(has_gic_relaxed_sync),
    /// 52-bit addressing and new page table encoding
    Lpa2(has_lpa2),
    /// 52-bit virtual address
    Va52(has_va52),
    /// 64-byte `store` with state return
    Ls64V(has_ls64_v),
    /// Relaxed break-before-make rules without TLB conflict aborts
    Bbml2Noabort(has_bbml2_noabort),
    /// CPU performance counters
    Pmuv3(has_pmuv3),
    /// `Stage`-1 permission indirect table
    S1pie(has_s1pie),
    /// Second group of system control registers
    Sctlr2(has_sctlr2),
    /// Reliability, availability, and maintainability extension
    Ras(has_ras),
    /// `RAS` 1.1 semantic breakdown
    Rasv1p1(has_rasv1p1),
    /// Second group: Translation control registers
    Tcr2(has_tcr2),
    /// Exception handling for defined EL0 access
    Tidcp1(has_tidcp1),
    /// `TLB` invalidation scope
    TlbRange(has_tlb_range),
    /// Hardware updates to table descriptor access flags
    Haft(has_haft),
    /// Hardware dirty bit update (`HD`/`DBM`) is independently selectable from
    /// hardware access bit `HA`.
    HwDbm(has_hw_dbm),
    /// Cache line size, index type, and heterogeneity differences
    CacheGeometry(has_cache_geometry),
    /// Memory partitioning and monitoring
    Mpam(has_mpam),
    /// EL0 runtime isolation of kernel mappings
    Kpti(has_kpti),
    /// Hardware access bit update (`TCR.HA`)
    HwAf(has_hw_af),
    /// `HAFDBS` exception not implemented, but `TCR`'s `HA`/`HD` bits violate `RES0`. Hidden
    /// implementation may also update `A`/`D` after `PTE` fault, requiring EL1 to explicitly clear
    /// and verify firmware contract.
    ErratumAmpereErratumAc03Cpu38(has_erratum_ampere_erratum_ac03_cpu38),
    /// A transaction waits to receive read data, while the CPU stops the read channel due to
    /// inability to receive writes, creating a cyclic wait and deadlock.
    Erratum826319(has_erratum826319),
    /// The `clean` operation may evict entries overlapping with same-address transactions, and
    /// after interconnect reordering, data integrity could be compromised.
    Erratum827319(has_erratum827319),
    /// The `store`/write prefetch competes with other `cluster` cache maintenance on the same
    /// address, and lines marked clean after `CleanShared` may still be
    /// incorrectly flagged as `dirty`.
    Erratum824069(has_erratum824069),
    /// load/store-exclusive sequences may concurrently modify cache lines at the same address
    /// across different `cluster`s, potentially corrupting data.
    Erratum819472(has_erratum819472),
    /// Mixing exclusive accesses to write-back memory with Device loads can deadlock.
    Erratum832075(has_erratum832075),
    /// Certain `ADRP` instruction sequences may compute incorrect addresses. The linker must scan
    /// and correct them after the final layout is determined.
    Erratum843419(has_erratum843419),
    /// Without a break-before-make update to `DBM`/`AP`, hardware `dirty` updates
    /// may use incorrect states.
    Erratum1024718(has_erratum1024718),
    /// Cortex-A55 address translation errata.
    Erratum1530923(has_erratum1530923),
    /// When one core executes `BBM` and another core accesses the same page, the `TLBI` completion
    /// does not guarantee that the previous access has completed, and a write may occur to a page
    /// that has already been unmapped.
    Erratum2441007(has_erratum2441007),
    /// After a mapping change, `TLBI`+`DSB` may complete before a read using the old translation
    /// becomes visible to other observers, violating read-after-read ordering.
    Erratum1286807(has_erratum1286807),
    /// After stepping an `SVC`, disabling stepping in the processor may prevent subsequent
    /// interrupt recognition. The exact triggering conditions for EL1 debugging
    /// still require verification.
    Erratum1463225(has_erratum1463225),
    /// After code modifications across cores, execution of old instructions may occur. It is
    /// essential to avoid users relying on `DIC` to omit required cache maintenance. Simply
    /// updating the kernel `flush` path is insufficient.
    Erratum1542419(has_erratum1542419),
    /// Non-cacheable/`Device` `load`, `exclusive`, and `PAR_EL1` access interactions may cause
    /// deadlock. Software must insert `DMB SY` before and after `PAR` reads.
    Erratum1508412(has_erratum1508412),
    /// When hardware updates page table dirty bits, it may violate architecture memory ordering
    /// rules. The affected `HD`/`DBM` must be disabled.
    Erratum2051678(has_erratum2051678),
    /// When sharing NEON resources, `BF16` computations may fail. Generation of affected code and
    /// hand-written instructions is prohibited. Merely hiding the user capability bit is
    /// insufficient to prevent execution.
    Erratum2658417(has_erratum2658417),
    /// Defect in ordering between `TLBI` completion and old access completion during concurrent
    /// page table updates and memory access.
    Erratum2441009(has_erratum2441009),
    /// The `AMU` counter may incorrectly increment, leading to erroneous frequency or scheduling
    /// capacity estimates.
    Erratum2457168(has_erratum2457168),
    /// When updating privilege bits and instruction fetch occur concurrently, `ESR`/`FAR` exception
    /// reporting may be corrupted and requires a stricter `BBM`/`TLBI` flow.
    Erratum2645198(has_erratum2645198),
    /// Speculated non-privileged `load` may use privileged translation, leaking privileged data.
    /// Every path returning to EL0 must be covered.
    Erratum2966298(has_erratum2966298),
    /// Speculate that non-privileged `load` privilege/translation behavior may leak kernel data.
    /// Employ EL0 return avoidance as required by the affected CPU.
    Erratum3117295(has_erratum3117295),
    /// `MSR` `SSBS` is not fully self-synchronizing. Later instructions may still observe the old
    /// speculation state. Insert an `SB` or `ISB` where required.
    Erratum3194386(has_erratum3194386),
    /// A `CMO` may report completion before its effects are visible to non-coherent agents. A
    /// device may see stale data or lose updates at handoff.
    Erratum4311569(has_erratum4311569),
    /// Erratum 22375 limits ITS tables to 8 MiB. Erratum 24313 requires ignoring the reported
    /// memory access type. Using the generic `TYPER` and `BASER` values can produce an
    /// unsupported table layout.
    ErratumCaviumErratum22375(has_erratum_cavium_erratum22375),
    /// Cross-node `IO` and `collection`/CPU mapping may cause `ITS` `SYNC` to hang. Synchronous
    /// commands cannot be issued solely via generic routing.
    ErratumCaviumErratum23144(has_erratum_cavium_erratum23144),
    /// Reading `ICC_IAR1_EL1` lacks required synchronization. Additionally, deactivated interrupts
    /// are re-presented to the CPU `interface`, requiring concurrent handling of acknowledgment
    /// sequences and spurious interrupts.
    ErratumCaviumErratum23154(has_erratum_cavium_erratum23154),
    /// A broadcast `TLBI` can corrupt instruction cache state and cause subsequent instruction
    /// fetches to fail. Follow the prescribed instruction cache maintenance sequence.
    ErratumCaviumErratum27456(has_erratum_cavium_erratum27456),
    /// Between `TTBR` update and corresponding context synchronization, `load`/`store`/`PRFM`
    /// operations may deliver a pseudo Data Abort to any hardware thread within the same core.
    ErratumCaviumTx2Erratum219(has_erratum_cavium_tx2_erratum219),
    /// With `NFD0` or `NFD1` set, certain memory translations may cause an undefined Data Abort
    /// with `DFSC` set to `0b111111`. Clear the relevant control bits.
    ErratumFujitsuErratum010001(has_erratum_fujitsu_erratum010001),
    /// The `TLB` or walk cache may store the wrong `ASID`. `Linux` clears the corresponding walk
    /// cache translation in the `KPTI` `entry` `trampoline`; `Moana` must validate the trigger
    /// window according to its own `TTBR`/`ASID` layout.
    ErratumQcomFalkorErratum1003(has_erratum_qcom_falkor_erratum1003),
    /// The `DSB` after `TLBI` `xxIS` may complete prematurely and must be re-executed with a `TLBI`
    /// followed by a completion barrier to ensure correct ordering.
    ErratumQcomFalkorErratum1009(has_erratum_qcom_falkor_erratum1009),
    /// `GITS_TYPER.ITT_Entry_size` reports 8 bytes (`0x7`) even though entries require 16 (`0xf`).
    /// Using the reported size gives an incorrect `ITT` layout.
    ErratumQcomQdf2400Erratum0065(has_erratum_qcom_qdf2400_erratum0065),
    /// When disabling the MMU, speculative instruction fetches may use the wrong address. Insert
    /// `ISB` at the required point.
    ErratumQcomFalkorErratumE1041(has_erratum_qcom_falkor_erratum_e1041),
    /// The `CnP` semantics of this implementation are incompatible with the generic kernel
    /// assumptions, even though `ID` is declared to support it, the
    /// generic `CnP` cannot be enabled.
    ErratumNvidiaCarmelCnpErratum(has_erratum_nvidia_carmel_cnp_erratum),
    /// The GIC's `AXI` supports only 32-bit physical addresses, making `ITS`/`LPI` tables above 4
    /// GiB inaccessible. It does not mean the entire CPU cannot use high memory.
    ErratumRockchipErratum3568002(has_erratum_rockchip_erratum3568002),
    /// The `SoC` does not provide `ACE`/`ACE`-`lite` for GIC. The `shareability` supported by the
    /// `IP` cannot be used on this integration. Shared table configuration and explicit cache
    /// maintenance are required.
    ErratumRockchipErratum3588001(has_erratum_rockchip_erratum3588001),
    /// Erratum in cross-core address translation for `CVE-2025-10263`.
    ErratumCve202510263(has_erratum_cve202510263),
    /// A generic counter may return erroneous values, corrupting monotonic time and `deadline`.
    /// Results are only accepted if consecutive double reads are equal, and retry exhaustion does
    /// not constitute a valid read.
    ErratumFslErratumA008585(has_erratum_fsl_erratum_a008585),
    /// The counter may return invalid values. Only accept differences between consecutive reads
    /// below 32, and both kernel and user direct paths must follow the same rule.
    ErratumHisiliconErratum161010101(has_erratum_hisilicon_erratum161010101),
    /// Reading `CNTVCT` or `CNTPCT` as bit 32 changes can combine parts of different counter
    /// values, causing time jumps and incorrect timeouts.
    Erratum858921(has_erratum858921),
    /// When `bit10` or higher bits flip, lower bits are ambiguous. Read values may jump forward or
    /// backward. Low-bit anomaly patterns must be filtered and bounded re-reads are required.
    ErratumSun50iErratumUnknown1(has_erratum_sun50i_erratum_unknown1),
    /// The next-page prefetcher has multiple known defects. After disabling `CPRE` for each context
    /// bank, validation must be read back, and security firmware blocking register modifications
    /// must not be ignored.
    ErratumArmSmmuMmu500CpreErrata(has_erratum_arm_smmu_mmu500_cpre_errata),
    /// Reports of `Unrecoverable` `SError` should actually be treated as `Uncontainable`, and
    /// execution must not continue or be treated as a regular isolatable error.
    ErratumN11349291(has_erratum_n11349291),
    /// Notification via `SMMU` `SEV` may not reliably wake up or observe completion. The capability
    /// must be disabled and bounded completion protocol must be used.
    ErratumMmu6001076982(has_erratum_mmu6001076982),
    /// Broadcast maintenance and command queue synchronization have defects; `Linux` disables `BTM`
    /// and enforces `CMDQ` synchronization. Omitting these constraints may cause the device to
    /// continue using stale translations.
    ErratumMmu7002812531(has_erratum_mmu7002812531),
    /// Deactivation of SPI/`ESPI` across cores via general CPU-`interface` may be erroneous. Use
    /// `distributor` `ICACTIVER` and specified barriers in context-matched scenarios.
    ErratumGic7002941627(has_erratum_gic7002941627),
    /// Reading reserved GIC registers causes a synchronous External Abort. Unknown registers should
    /// not be treated as read-zero. Avoid reading `GICD_TYPER2`.
    ErratumCavium38539(has_erratum_cavium38539),
    /// `ASID`/`VMID` numbers must be uniquely allocated across all `SMMU` instances. Reuse of the
    /// same number is not allowed, as it may compromise device address space isolation.
    ErratumCavium27704(has_erratum_cavium27704),
    /// The platform may use a shared `IRQ` to carry interrupts from multiple `SMMU` sources. All
    /// sources must be handled based on actual connections. A speculative implementation cannot be
    /// enabled solely based on registration numbers.
    ErratumTx274(has_erratum_tx274),
    /// There are implementations where the second page register space is unavailable. Such cases
    /// must comply with platform constraints by avoiding `page1`. Unverified mapping numbers must
    /// not be used as executable configurations.
    ErratumTx2126(has_erratum_tx2126),
    /// The interconnect does not support 64-bit register accesses. Accesses must be split and a
    /// compatible page table format must be used. Direct generic `readq`/`writeq` may be incorrect.
    ErratumMmu500582743(has_erratum_mmu500582743),
    /// Some `distributor` accesses require routing to the `GICD` `alias` based on the interrupt's
    /// chip, and using a unified `base` results in accessing the wrong instance.
    ErratumT241Fabric4(has_erratum_t241_fabric4),
    /// The `SMMU` configuration of prefetch commands has a defect: prefetch should be skipped, and
    /// actual configuration, failure, and completion synchronization should be retained. Prefetch
    /// cannot serve as a correctness precondition.
    ErratumHisi161010701(has_erratum_hisi161010701),
    /// `GICD_TYPER` misreports `ESPI`/adjacent reserved bits, causing drivers to potentially manage
    /// non-existent interrupts. The capability decoding must be corrected.
    ErratumHisi161010803(has_erratum_hisi161010803),
    /// Event counter writes are unreliable and cannot use initial value writing for counting. Must
    /// use only read differential/rollback handling, and pair with `HARDEN_DISABLE`.
    ErratumHisi162001800(has_erratum_hisi162001800),
    /// The PMU `disable` may not fully halt the counter, leading to incorrect statistics or
    /// lingering interrupts. The complete sequence of counter disable must be enforced.
    ErratumHisi162001900(has_erratum_hisi162001900),
    /// The GIC `affinity` level encoding differs from the general `MPIDR` mapping. Direct use of
    /// generic encoding might route SGI/SPI to the wrong CPU.
    ErratumAsr8601001(has_erratum_asr8601001),
    /// GIC security state integration violates general security assumptions, and `Group0`/priority
    /// masking cannot be handled as usual. The correct path must be selected based on actual
    /// firmware permissions.
    ErratumRk3399Gic(has_erratum_rk3399_gic),
    /// Certain memory accesses and 64-bit integer multiply-accumulate sequences may produce
    /// incorrect results; `LLVM` avoids this by adjusting the machine instruction sequence.
    ErratumA53835769(has_erratum_a53835769),
    /// `Spectre`-`v1`: The attacker exploits flawed conditional branch prediction to bypass
    /// boundary checks, leaking data via speculative access and cache side-channel leaks.
    MitigationV1(has_mitigation_v1),
    /// `Spectre`-`v2`: The attacker trains indirect branch prediction to cause the victim to
    /// speculatively jump to an instruction sequence that leaks data.
    MitigationV2(has_mitigation_v2),
    /// `Spectre`-`v3a`: Speculative reading of system registers it has no permission to access,
    /// leaking information via side channels, such as privilege vector address.
    MitigationV3a(has_mitigation_v3a),
    /// `Spectre`-`v4`: Speculatively bypasses a stored address before it has been resolved, uses
    /// the old value, and may leak sensitive data.
    MitigationV4(has_mitigation_v4),
    /// `Spectre`-`BHB`: The attacker manipulates branch history to cause the victim to take an
    /// erroneous branch prediction after a trust boundary is crossed, enabling data leakage.
    MitigationBhb(has_mitigation_bhb),
    /// `SLS` (straight-line speculation): The CPU, after a conditional control transfer,
    /// speculatively executes instructions that should not have been executed, along the subsequent
    /// sequential addresses.
    MitigationSls(has_mitigation_sls),
}
