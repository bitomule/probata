#!/usr/bin/env bash
# spec: repository/probata-s-own-specs-are-clean [cli]
# Probata's own specs, specs/<component>/<component>.feature and its companions, are clean.
set -euo pipefail
probata="$1"
report="$("$probata" check specs 2>&1)"
echo "$report"
grep -q " 0 errors, 0 warnings$" <<<"$report"
