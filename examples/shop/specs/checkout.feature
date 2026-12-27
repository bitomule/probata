Feature: Checkout

  @manual
  Scenario: Buyer completes purchase
    Rests on: hold-payments
    When the buyer confirms the item arrived as described
    Then the transaction closes and the held payment reaches the seller within one day

  @bazel
  Scenario: Refund window
    Rests on: hold-payments
    When the buyer asks for a refund within 48 hours of delivery
    Then the refund is granted, because the payment has not reached the seller yet

  @bazel
  Rule: Shipping price
    When: a basket is checked out
    Then: shipping is charged by the parcel's weight and the basket's total

    Scenario: Heavy parcels
      When the parcel weighs more than 30 kg
      Then shipping costs 12 €

    Scenario: Free over 50
      When the basket is over 50 € and the parcel is not heavy
      Then shipping is free

  @lint
  Rule: Tests of a held payment give the time
    Applies to: hold-payments
    When: a test proves a rule that rests on holding the buyer's payment
    Then: it gives the time as a value and never reads the system clock
