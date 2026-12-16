@integration
Feature: Shipping

  Scenario: Refunds are recorded
    When the shipping of a returned parcel is refunded
    Then the shipping refund is recorded against the parcel

  Scenario: Parcels are weighed
    When a parcel is booked
    Then its price follows its weight
