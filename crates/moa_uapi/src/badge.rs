//! IPC peer identifier and notification bitset.

use moa_types::newtype;

newtype! {
    /// 64-bit identifier written by the kernel upon reception.
    ///
    /// An endpoint delivers the sender's capability badge. A notification delivers the bitwise
    /// OR of all pending badges. Constructing a `Badge` leaves kernel capabilities unchanged.
    ///
    /// Zero is valid. A nonblocking receiver needs an application convention to distinguish
    /// a zero badge from an empty receive.
    pub struct Badge(u64);
}
