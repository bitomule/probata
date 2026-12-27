from src.shipping.parcels import price


# spec: shipping/parcels-are-weighed
def test_price_follows_weight():
    assert price(1) == 4
    assert price(5) == 7
