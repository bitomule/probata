from src.billing.refunds import record
from src.shipping.parcels import refund_shipping


# spec: billing/refunds-are-recorded [unit]
def test_a_refund_is_recorded_against_its_order():
    assert record([], "order-1", 20) == [("order-1", 20)]


# spec: shipping/refunds-are-recorded [integration]
def test_a_shipping_refund_is_recorded_against_its_parcel():
    assert refund_shipping([], "parcel-1", 4) == [("parcel-1", 4)]
