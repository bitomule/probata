pub struct Order {
    state: &'static str,
}

impl Order {
    pub fn placed() -> Self {
        Order { state: "placed" }
    }

    pub fn delivered() -> Self {
        Order { state: "delivered" }
    }

    // spec: checkout/Order/pay
    pub fn pay(self) -> Self {
        assert_eq!(self.state, "placed");
        Order { state: "paid" }
    }

    pub fn refund(self) -> Self {
        assert_eq!(self.state, "delivered");
        Order { state: "refunded" }
    }

    pub fn state(&self) -> &str {
        self.state
    }
}
