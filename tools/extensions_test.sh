#!/usr/bin/env bash
# implements: protocol
# The method packages' own tests: their protocol answers on fake tools.
# spec: extensions/extensions-check-more-than-bazel-tests/prove-a-screen-change-with-its-accessibility-tree/read-the-tree-and-the-lines-a-rule-expects [cli]
# spec: extensions/extensions-check-more-than-bazel-tests/prove-a-screen-change-with-its-accessibility-tree/capture-the-base-and-the-branch-in-one-work-tree [cli]
set -euo pipefail
for t in extensions/*/test_*.py; do
  python3 -B "$t"
done
