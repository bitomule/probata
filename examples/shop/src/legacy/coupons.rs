pub fn apply_coupon(total: f64, code: &str) -> f64 {
    match code {
        "WELCOME10" => total * 0.9,
        "SUMMER" if total > 30.0 => total - 5.0,
        _ => total,
    }
}

pub fn coupon_expired(days_since_issue: u32) -> bool {
    days_since_issue > 30
}
