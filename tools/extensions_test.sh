#!/usr/bin/env bash
# implements: protocol
# spec: extensions/extensions-check-more-than-bazel-tests/run-a-mav-flow/pass-only-a-replayed-flow-that-ran-every-step
# spec: extensions/extensions-check-more-than-bazel-tests/run-a-mav-flow/a-flow-mav-could-not-run-records-nothing
# spec: adapters/projects-can-choose-how-to-run-each-kind-of-check/a-shared-bazel-run-credits-only-checks-whose-targets-passed/discover-test-sources
# spec: adapters/projects-can-choose-how-to-run-each-kind-of-check/a-shared-bazel-run-credits-only-checks-whose-targets-passed/reject-incomplete-discovery
# spec: adapters/projects-can-choose-how-to-run-each-kind-of-check/a-shared-bazel-run-credits-only-checks-whose-targets-passed/require-a-complete-mapping
# spec: adapters/projects-can-choose-how-to-run-each-kind-of-check/a-shared-bazel-run-credits-only-checks-whose-targets-passed/batch-overlapping-targets
# spec: adapters/projects-can-choose-how-to-run-each-kind-of-check/a-shared-bazel-run-credits-only-checks-whose-targets-passed/reuse-unchanged-targets
# spec: adapters/projects-can-choose-how-to-run-each-kind-of-check/a-shared-bazel-run-credits-only-checks-whose-targets-passed/run-shared-targets-once
# spec: adapters/projects-can-choose-how-to-run-each-kind-of-check/a-shared-bazel-run-credits-only-checks-whose-targets-passed/reject-uncertain-builds
# spec: adapters/projects-can-choose-how-to-run-each-kind-of-check/a-shared-bazel-run-credits-only-checks-whose-targets-passed/count-execution-not-the-queue
# spec: adapters/projects-can-choose-how-to-run-each-kind-of-check/a-shared-bazel-run-credits-only-checks-whose-targets-passed/run-shared-targets-once-per-pass
# spec: adapters/projects-can-choose-how-to-run-each-kind-of-check/a-shared-bazel-run-credits-only-checks-whose-targets-passed/say-why-a-marked-test-did-not-pass
# The method packages' own tests: their protocol answers on fake tools.
set -euo pipefail
for t in extensions/*/test_*.py; do
  python3 -B "$t"
done
