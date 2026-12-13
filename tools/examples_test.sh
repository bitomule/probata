#!/usr/bin/env bash
# spec: distribution/ship-working-examples [cli]
# Every folder under examples/ is its own workspace, and so is extensions/: their specs pass
# `probata check` and are already canonical.
set -euo pipefail
probata="$1"
for workspace in examples/*/ extensions/; do
  "$probata" check "$workspace"
  "$probata" fmt --check "$workspace"
done
