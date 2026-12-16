@unit
Feature: Billing

  @decision:refund-to-card
  Scenario: Refunds are recorded
    When a refund is paid
    Then the refund is recorded against the order with its amount

  @decision:refund-to-balance
  Scenario: Refund what is left
    When the buyer asks for a refund after a partial refund
    Then only the amount not refunded yet is paid
