use refund::refund_granted;

// spec: checkout/refund-window [unit]
#[test]
fn a_refund_asked_for_within_48_hours_of_delivery_is_granted() {
    assert!(refund_granted(47));
    assert!(!refund_granted(49));
}
