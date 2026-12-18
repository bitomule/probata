// implements: checkout/refund-window

/// Whether a refund asked for `hours_since_delivery` hours after delivery is granted: the shop
/// holds the payment for 48 hours, so until then it can still give it back. The caller gives the
/// time; nothing here reads a clock.
pub fn refund_granted(hours_since_delivery: u32) -> bool {
    hours_since_delivery <= 48
}
