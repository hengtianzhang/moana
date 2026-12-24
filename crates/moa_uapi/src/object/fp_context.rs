// SPDX-License-Identifier: Apache-2.0
//! Operations on thread floating-point and SIMD contexts.

use moa_types::repr_enum;

repr_enum! {
    /// Methods of [`FpContext`](crate::FpContext). All registers of a newly created object are
    /// zeroed. Automatically unbind when the last context capability is deleted or when the target
    /// TCB is destroyed.
    pub enum FpContextOp: u64, start = 1, step = 1 {
        /// `pub fn fp_context_bind(fp: Cap<FpContext>, tcb: Cap<Tcb>) -> ErrorCode;`
        ///
        /// Use `MessageInfo::with_caps(1, 1, 0)`, carrying capability 0 to target TCB. Return
        /// `IllegalOperation` if either party already has a binding. After binding, when a thread
        /// executes FP or SIMD instructions, it uses the register context of this object.
        Bind,
        /// `pub fn fp_context_unbind(fp: Cap<FpContext>) -> ErrorCode;`
        ///
        /// Use `MessageInfo::new(2, 0)`. Preserve register context for use in the next binding.
        /// Returns `IllegalOperation` when not bound. After unbinding, execution of FP or SIMD
        /// instructions triggers a `UserException`.
        Unbind,
        /// ```text
        /// pub fn fp_context_read_registers(fp: Cap<FpContext>, start: u64, count: u64)
        ///     -> (ErrorCode, u64);
        /// ```
        ///
        /// Two request words MR0 and MR1 successively hold `start` and `count`. The range must be
        /// non-empty and within the valid word count of the
        /// [`UserFpContext`](crate::UserFpContext). The kernel writes the selected words to the
        /// caller's IPC buffer at `msg[start..start + count]`. A missing writable buffer returns
        /// `TruncatedMessage`. On success the reply contains no message words and the standard
        /// library returns `count`.
        ReadRegisters,
        /// ```text
        /// pub fn fp_context_write_registers(fp: Cap<FpContext>, start: u64, count: u64)
        ///     -> ErrorCode;
        /// ```
        ///
        /// Two request words MR0 and MR1 successively hold `start` and `count`.
        /// The kernel reads context words from the IPC buffer of the calling thread at
        /// `msg[start..start + count]` with matching indices.
        /// The range must be non-empty and within [`UserFpContext`](crate::UserFpContext).
        /// A missing readable buffer returns `TruncatedMessage`. A successful reply contains no
        /// message words.
        /// On binding, writes update the target thread's FP/SIMD context.
        WriteRegisters,
    }
}
