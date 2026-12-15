from src.billing.refunds import what_is_left


# spec: billing/refund-what-is-left [unit]
def test_only_what_is_left_is_paid():
    assert what_is_left(30, 10) == 20
    assert what_is_left(30, 40) == 0
