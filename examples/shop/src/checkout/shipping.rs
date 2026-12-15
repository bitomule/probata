// implements: checkout
// implements: checkout/shipping-price
mod order;
pub use order::Order;

pub fn shipping_price(weight_kg: f64, basket_eur: f64) -> f64 {
    // implements: checkout/shipping-price/heavy-parcels
    if weight_kg > 30.0 {
        return 12.0;
    }
    // implements: checkout/shipping-price/free-over-50
    if basket_eur > 50.0 {
        return 0.0;
    }
    4.99
}
