from src.billing.refunds import what_is_left
from src.shipping.parcels import price

assert what_is_left(price(1), 0) == 4
