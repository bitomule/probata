# implements: shipping
def price(weight_kg):
    return 4 if weight_kg <= 2 else 4 + (weight_kg - 2)


def refund_shipping(ledger, parcel, amount):
    ledger.append((parcel, amount))
    return ledger
