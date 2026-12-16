@unit
Feature: Billing

  @decision:refund-to-card
  Scenario: Refunds are recorded
    When a refund is paid
    Then the refund is recorded against the order with its amount

  @decision:refund-to-balance
  Scenario: Refund what is left
    When the buyer asks for a refund after a partial refund
    Then only the amount not refunded yet is paid, to the shop balance

  @decision:refund-to-balance
  Scenario: Refunds name their reason
    When a refund is recorded
    Then it names why the buyer was refunded
