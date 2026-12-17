#!/usr/bin/env bash
set -euo pipefail
# spec: runtime/a-developer-can-start-a-project-with-one-command/initialise-a-project [cli]
probata="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
unset BUILD_WORKING_DIRECTORY GIT_DIR GIT_INDEX_FILE GIT_WORK_TREE
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
cd "$work"

"$probata" init project > /dev/null
test -f project/specs/probata.toml
test -f project/specs/example.feature
"$probata" check project > /dev/null

echo "kept" >> project/specs/probata.toml
before="$(find project -type f | sort | xargs cat | shasum)"
if "$probata" init project 2> /dev/null; then
  echo "init overwrote an existing project" >&2
  exit 1
fi
test "$before" = "$(find project -type f | sort | xargs cat | shasum)"
