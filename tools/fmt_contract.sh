#!/usr/bin/env bash
# implements: protocol
# Run with bash fmt_contract.sh /path/to/probata
set -euo pipefail
p="${1:-probata}"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
file="$work/chat.probata"
printf 'component  chat ;\nrule login { does "Open login"; }\n' > "$file"
cp "$file" "$work/before"

# spec: formatting/checking-leaves-files-untouched-and-formatting-twice-gives-the-same-result/check-is-read-only [cli]
rc=0
"$p" fmt --check "$file" > "$work/report" || rc=$?
test "$rc" -eq 1
grep -Fxq "$file" "$work/report"
cmp "$work/before" "$file"
echo "PASS check-is-read-only"

# spec: formatting/checking-leaves-files-untouched-and-formatting-twice-gives-the-same-result/formatting-is-stable [cli]
"$p" fmt "$file" > "$work/report"
cp "$file" "$work/once"
"$p" fmt "$file" > "$work/report"
cmp "$work/once" "$file"
echo "PASS formatting-is-stable"

# spec: formatting/checking-leaves-files-untouched-and-formatting-twice-gives-the-same-result/check-is-read-only [cli]
"$p" fmt --check "$file" > "$work/report"
test ! -s "$work/report"
cmp "$work/once" "$file"
echo "PASS check-on-canonical-input"

# The first pass must also retain the input rule.
printf 'component chat;\n\nrule login {\n  does "Open login";\n}\n' > "$work/expected"
cmp "$work/expected" "$work/once"
echo "PASS expected-first-output"
