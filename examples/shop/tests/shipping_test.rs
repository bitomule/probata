use shop::shipping_price;

// spec: checkout/shipping-price/heavy
#[test]
fn heavy_parcel_costs_twelve() {
    assert_eq!(shipping_price(31.0, 10.0), 12.0);
}

// spec: checkout/shiping-price/free-over-50
#[test]
fn free_over_fifty() {
    assert_eq!(shipping_price(1.0, 60.0), 0.0);
}
