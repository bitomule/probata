#!/usr/bin/env bash
# The extensions' own tests: the e2e flow reader and checks, the unit marks and runs, and the
# protocol answers of both, on the deeplink example's flows and fake tools.
set -euo pipefail
for t in extensions/*/test_*.py; do
  python3 -B "$t"
done
