use shop::Order;

// spec: checkout/Order/pay [unit]
#[test]
fn paying_moves_a_placed_order_to_paid() {
    assert_eq!(Order::placed().pay().state(), "paid");
}

// spec: checkout/Order/refund [unit]
#[test]
fn refunding_a_delivered_order() {
    assert_eq!(Order::delivered().refund().state(), "refunded");
}
