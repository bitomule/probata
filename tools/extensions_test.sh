#!/usr/bin/env bash
# The method packages' own tests: their protocol answers on fake tools.
set -euo pipefail
for t in extensions/*/test_*.py; do
  python3 -B "$t"
done
