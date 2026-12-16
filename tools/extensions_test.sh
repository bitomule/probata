#!/usr/bin/env bash
# implements: protocol
# spec: extensions/extensions-check-more-than-bazel-tests/run-a-mav-flow/pass-only-a-replayed-flow-that-ran-every-step [cli]
# spec: extensions/extensions-check-more-than-bazel-tests/run-a-mav-flow/a-flow-mav-could-not-run-records-nothing [cli]
# The method packages' own tests: their protocol answers on fake tools.
set -euo pipefail
for t in extensions/*/test_*.py; do
  python3 -B "$t"
done
