//! Test of capability address exposure types, translation, and representation.

use core::fmt::Debug;
use core::hash::Hash;
use core::mem::{align_of, size_of};

use moa_uapi::{
    AnyObject, CNode, Cap, Endpoint, Notification, Reply, SchedBindable, Tcb, Waitable,
};

// Alignment of type tags and trait implementations should not affect capability addresses.
#[repr(align(256))]
struct Marker;

const ADDRESS: Cap<Endpoint> = Cap::from(0xffff_ffff_ffff_fffe);
const ERASED: Cap<AnyObject> = ADDRESS.erase();

const fn assert_address_traits<T: Copy + Clone + Debug + Eq + Hash + Send + Sync>() {}

#[test]
fn capability_address_does_not_own_the_type_marker() {
    assert_address_traits::<Cap<Marker>>();
    assert_eq!(size_of::<Cap<Marker>>(), 8);
    assert_eq!(align_of::<Cap<Marker>>(), align_of::<u64>());
    assert_eq!(size_of::<Cap<Endpoint>>(), 8);
    assert_eq!(size_of::<Cap<Notification>>(), 8);
    assert_eq!(size_of::<Cap<Reply>>(), 8);
    assert_eq!(size_of::<Cap<CNode>>(), 8);
    assert_eq!(size_of::<Cap<Waitable>>(), 8);
    assert_eq!(size_of::<Cap<AnyObject>>(), 8);
}

#[test]
fn raw_addresses_and_erasure_preserve_all_bits() {
    assert_eq!(ADDRESS.value(), ERASED.value());
    for raw in [0, 1, 1 << 32, 1 << 63, u64::MAX] {
        let address = Cap::<Endpoint>::from(raw);
        let copied = address;
        assert_eq!(address.value(), raw);
        assert_eq!(address, copied);
        assert_eq!(address.erase().value(), raw);
    }
}

#[test]
fn endpoint_and_notification_convert_to_receive_sources() {
    let endpoint = Cap::<Endpoint>::from(23);
    let notification = Cap::<Notification>::from(47);
    let endpoint_source: Cap<Waitable> = endpoint.into();
    let notification_source: Cap<Waitable> = notification.into();
    assert_eq!(endpoint_source.value(), 23);
    assert_eq!(notification_source.value(), 47);
    assert_eq!(endpoint_source.erase(), endpoint.erase());
    assert_eq!(notification_source.erase(), notification.erase());
}

#[test]
fn tcb_and_notification_convert_to_scheduling_targets() {
    for value in [0, 1, 1 << 63, u64::MAX] {
        let tcb = Cap::<Tcb>::from(value);
        let notification = Cap::<Notification>::from(value);
        let tcb_target: Cap<SchedBindable> = tcb.into();
        let notification_target: Cap<SchedBindable> = notification.into();
        assert_eq!(tcb_target.value(), value);
        assert_eq!(notification_target.value(), value);
    }
    assert_eq!(size_of::<Cap<SchedBindable>>(), 8);
}
