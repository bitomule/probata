# implements: billing
def what_is_left(paid, refunded):
    return max(paid - refunded, 0)


def record(ledger, order, amount):
    ledger.append((order, amount))
    return ledger
