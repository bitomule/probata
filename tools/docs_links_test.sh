#!/usr/bin/env bash
set -euo pipefail
# spec: distribution/a-reader-can-follow-every-link-of-the-documentation/relative-links-resolve [cli]
python3 -I - <<'PY'
import re
import sys
from pathlib import Path

LINK = re.compile(r'(?<!!)\[[^\]]*\]\(([^)\s]+)(?:\s+"[^"]*")?\)|^\[[^\]]+\]:\s*(\S+)', re.M)
FENCE = re.compile(r'^(```|~~~).*?^\1', re.M | re.S)
EXTERNAL = re.compile(r'^([a-z][a-z0-9+.-]*:|#|//)', re.I)

broken = []
for page in sorted(Path('.').rglob('*.md')):
    if any(part in ('node_modules', 'target') or part.startswith(('bazel-', '.')) for part in page.parts):
        continue
    text = FENCE.sub('', page.read_text())
    for match in LINK.finditer(text):
        target = match.group(1) or match.group(2)
        if EXTERNAL.match(target):
            continue
        path = target.split('#')[0].split('?')[0]
        if path and not (page.parent / path).exists():
            broken.append(f'{page}: {target}')
if broken:
    sys.exit('broken links:\n' + '\n'.join(broken))
PY
