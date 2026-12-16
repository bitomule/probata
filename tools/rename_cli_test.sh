#!/usr/bin/env bash
# spec: language/authors-can-reuse-methods-across-files-and-find-naming-mistakes/renaming-keeps-marks-and-results [cli]
# `probata rename --to` fixes the references a move left dangling, where `check` refuses the same spec.
set -euo pipefail
probata="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir -p "$work"/{specs,tests}
cd "$work"
mkdir -p specs/shop specs/pay
cat > specs/probata.toml <<'SPEC'
[method.unit]
SPEC
cat > specs/shop/shop.feature <<'SPEC'
@unit
Feature: Shop

  Scenario: Receipt
    When a basket is paid, see [[price]]
    Then a receipt names the charge of [[pay/price]]
SPEC
printf 'depends = ["pay"]\n' > specs/shop/shop.toml
cat > specs/pay/pay.feature <<'SPEC'
@unit
Feature: Pay

  Scenario: Price
    When a basket is checked out
    Then shipping is charged
SPEC
printf '// %s shop/price [unit]\n' 'spec:' > tests/price.rs

if "$probata" check > check.out 2>&1; then echo "check accepted the dangling reference"; exit 1; fi
grep -q 'P093' check.out

"$probata" rename shop/price --to pay/price > rename.out
grep -q 'shop/price -> pay/price' rename.out
grep -q 'see \[\[pay/price\]\]' specs/shop/shop.feature
grep -q '^// [s]pec: pay/price \[unit\]$' tests/price.rs
"$probata" check

if "$probata" rename shop/price --title Cost > refused.out 2>&1; then echo "retitling a rule that is gone was accepted"; exit 1; fi
