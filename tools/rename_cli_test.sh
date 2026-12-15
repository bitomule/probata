#!/usr/bin/env bash
# spec: language/authors-can-reuse-methods-across-files-and-find-naming-mistakes/renaming-keeps-marks-and-results [cli]
# `probata rename --to` fixes the references a move left dangling, where `check` refuses the same spec.
set -euo pipefail
probata="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir -p "$work"/{specs,tests}
cd "$work"
cat > specs/shop.probata <<'SPEC'
component shop {
  owns "src/shop/"
  depends on pay
}

method unit;

rule "Receipt" {
  when: "a basket is paid, see [[price]]"
  then: "a receipt names the charge of [[pay/price]]"
  verify: [unit]
}
SPEC
cat > specs/pay.probata <<'SPEC'
component pay {
  owns "src/pay/"
}

rule "Price" {
  when: "a basket is checked out"
  then: "shipping is charged"
  verify: [unit]
}
SPEC
printf '// %s shop/price [unit]\n' 'spec:' > tests/price.rs

if "$probata" check > check.out 2>&1; then echo "check accepted the dangling reference"; exit 1; fi
grep -q 'P093' check.out

"$probata" rename shop/price --to pay/price > rename.out
grep -q 'shop/price -> pay/price' rename.out
grep -q 'see \[\[pay/price\]\]' specs/shop.probata
grep -q '^// [s]pec: pay/price \[unit\]$' tests/price.rs
"$probata" check

if "$probata" rename shop/price --title Cost > refused.out 2>&1; then echo "retitling a rule that is gone was accepted"; exit 1; fi
