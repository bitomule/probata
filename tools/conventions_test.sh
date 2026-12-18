#!/usr/bin/env bash
# Conventions through the command line, on a copy of the example shop: its convention "Tests of a
# held payment give the time" applies to `checkout/hold-payments`, and its runner,
# `tools/fake-clock`, fails a rule whose tests read the system clock.
set -euo pipefail
unset BUILD_WORKING_DIRECTORY GIT_DIR GIT_INDEX_FILE GIT_WORK_TREE
probata="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
shop="$(cd examples/shop && pwd)"
python3 -I - "$probata" "$shop" <<'PY'
import json, os, shutil, stat, subprocess, sys, tempfile
from pathlib import Path

probata, shop = sys.argv[1], sys.argv[2]
CONVENTION = "checkout/tests-of-a-held-payment-give-the-time"


def run(code, *args):
    r = subprocess.run([probata, *args], text=True, capture_output=True)
    assert r.returncode == code, (args, r.returncode, r.stdout, r.stderr)
    return r.stdout


def mine(items):
    return [(i["method"], i["kind"], i["state"], i.get("on")) for i in items if i["subject"] == CONVENTION]


with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp) / "shop"
    shutil.copytree(shop, root, symlinks=False)
    for p in root.rglob("*"):
        if p.is_file():
            p.chmod(p.stat().st_mode | stat.S_IWUSR)
    runner = root / "tools/fake-clock"
    runner.chmod(runner.stat().st_mode | stat.S_IXUSR)
    os.chdir(root)
    subprocess.run(["git", "init", "-q"], check=True)
    feature = Path("specs/checkout.feature")
    original = feature.read_text()

    # spec: language/authors-can-write-a-convention-once-for-every-rule-that-rests-on-a-decision/declare-a-convention [cli]
    assert " 0 errors, 0 warnings" in run(0, "check")
    views = json.loads(run(0, "view", "--ref", CONVENTION))["views"]
    assert [v["applies_to"] for v in views] == ["checkout/hold-payments"], views
    graph = json.loads(run(0, "graph"))
    assert {r["ref"]: r.get("applies_to") for r in graph["rules"]}[CONVENTION] == "checkout/hold-payments"
    assert all("applies_to" not in r for r in graph["rules"] if r["ref"] != CONVENTION)
    feature.write_text(original.replace("Applies to: hold-payments", "Applies to: hold-everything"))
    assert "error[P096]" in run(1, "check")
    feature.write_text(original)

    # spec: verification/a-convention-is-checked-on-every-rule-that-follows-it/a-convention-passes-with-the-tests-that-follow-it-and-fails-with-one-that-breaks-it [cli]
    out = json.loads(run(1, "validate", "--json", "--offline"))
    ran = {r["check"]: r["passed"] for r in out["ran"]}
    assert ran == {CONVENTION + "[lint]@checkout/buyer-completes-purchase": True, CONVENTION + "[lint]@checkout/refund-window": True}, ran
    assert mine(out["items"]) == [], out["items"]
    test = Path("tests/refund_test.rs")
    tests = test.read_text()
    test.write_text(tests + "\n// " + "spec: checkout/refund-window [unit]\n#[test]\nfn granted_today() {\n    assert!(std::time::SystemTime::now().elapsed().is_ok());\n}\n")
    out = json.loads(run(1, "validate", "--json", "--offline"))
    assert [(r["check"], r["passed"]) for r in out["ran"]] == [(CONVENTION + "[lint]@checkout/refund-window", False)], out["ran"]
    assert "reads the system clock" in out["ran"][0]["detail"], out["ran"]
    assert mine(out["items"]) == [("lint", "test", "unmet", "checkout/refund-window")], out["items"]
    text = run(1, "validate", "--list")
    assert "test     unmet   " + CONVENTION + " [lint] on checkout/refund-window" in text, text

    # spec: verification/a-convention-is-checked-on-every-rule-that-follows-it/validate-status-and-coverage-show-each-convention-check [cli]
    rows = {r["ref"]: r for r in json.loads(run(1, "status", "--json"))}
    assert rows[CONVENTION]["state"] == "failed", rows[CONVENTION]
    assert rows[CONVENTION]["checks"] == [
        {"method": "lint", "on": "checkout/buyer-completes-purchase", "state": "passed"},
        {"method": "lint", "on": "checkout/refund-window", "state": "failed"},
    ], rows[CONVENTION]
    assert "checks" not in rows["checkout/refund-window"]
    text = run(1, "status")
    assert "lint on checkout/refund-window: failed" in text, text
    # The shop has two broken marks on purpose (C003): coverage exits 1.
    report = json.loads(run(1, "coverage", "--json"))
    [convention] = report["conventions"]
    assert convention["ref"] == CONVENTION and convention["applies_to"] == "checkout/hold-payments", convention
    assert [(c["on"], c["tests"], c["state"]) for c in convention["checks"]] == [
        ("checkout/buyer-completes-purchase", [], "passed"),
        ("checkout/refund-window", ["tests/refund_test.rs:3", "tests/refund_test.rs:10"], "failed"),
    ], convention
    text = run(1, "coverage")
    assert "lint on checkout/refund-window: 2 tests, 3 code files: failed" in text, text

    # spec: projections/developers-can-trace-a-file-to-its-rules-and-tests/see-the-conventions-that-apply [cli]
    def follows(v, rule):
        [c] = [c for c in v["components"] if c["id"] == "checkout"]
        [r] = [r for r in c["rules"] if r["ref"] == rule]
        return [(k["ref"], k["properties"]["then"].startswith("it gives the time"), k["methods"], k["state"]) for k in r["conventions"]]
    for scope in (["--rule", "checkout/refund-window"], ["--component", "checkout"], ["src/checkout/refund.rs"]):
        v = json.loads(run(0, "context", "--json", *scope))
        assert follows(v, "checkout/refund-window") == [(CONVENTION, True, ["lint"], "failed")], (scope, v)
    v = json.loads(run(0, "context", "--json", "--component", "checkout"))
    [owned] = v["components"][0]["conventions"]
    assert [(s["ref"], s["state"]) for s in owned["subjects"]] == [("checkout/buyer-completes-purchase", "passed"), ("checkout/refund-window", "failed")], owned
    assert follows(v, "checkout/shipping-price/heavy-parcels") == []
    text = run(0, "context", "--rule", "checkout/refund-window")
    assert 'follows "Tests of a held payment give the time"' in text, text
    test.write_text(tests)
    assert mine(json.loads(run(1, "validate", "--json", "--offline"))["items"]) == []

    # spec: verification/a-convention-is-checked-on-every-rule-that-follows-it/a-convention-without-subjects-cannot-pass [cli]
    feature.write_text(original.replace("    Rests on: hold-payments\n", ""))
    report = run(0, "check")
    assert "warning[W117]" in report and "checkout/hold-payments" in report, report
    out = json.loads(run(1, "validate", "--json", "--offline"))
    assert not any(r["check"].startswith(CONVENTION) for r in out["ran"]), out["ran"]
    assert mine(out["items"]) == [("lint", "untested", "missing", None)], out["items"]
    [item] = [i for i in out["items"] if i["subject"] == CONVENTION]
    assert any("no rule rests on checkout/hold-payments" in line for line in item["read"]), item
    rows = {r["ref"]: r for r in json.loads(run(1, "status", "--json", "--strict"))}
    assert rows[CONVENTION]["state"] == "not-verified", rows[CONVENTION]
    assert rows[CONVENTION]["checks"] == [{"method": "lint", "on": None, "state": "not-verified"}], rows[CONVENTION]
    feature.write_text(original)

    # spec: verification/a-convention-is-checked-on-every-rule-that-follows-it/an-agent-judges-a-convention-on-each-rule-that-follows-it [cli]
    methods = Path("specs/probata.toml")
    methods.write_text(methods.read_text() + '\n[method.review]\njudged = "agent"\n')
    convention_tags = "  @lint\n  Rule: Tests of a held payment give the time\n    Applies to: hold-payments\n"
    assert convention_tags in original
    feature.write_text(original.replace(convention_tags, convention_tags.replace("@lint", "@lint @review") + "    Criteria: every test gives the time as a value\n"))
    assert " 0 errors, 0 warnings" in run(0, "check")
    out = json.loads(run(1, "validate", "--json", "--offline"))
    assert all(r["passed"] for r in out["ran"]), out["ran"]
    assert mine(out["items"]) == [
        ("review", "judgment", "missing", "checkout/buyer-completes-purchase"),
        ("review", "judgment", "missing", "checkout/refund-window"),
    ], out["items"]
    [refund] = [i for i in out["items"] if i["subject"] == CONVENTION and i["on"] == "checkout/refund-window"]
    assert "[review] criterion: every test gives the time as a value" in refund["read"], refund
    assert "[review] test tests/refund_test.rs:3" in refund["read"], refund
    assert any(line.startswith("[review] code src/checkout/") for line in refund["read"]), refund
    text = run(1, "validate", "--list")
    assert "judgment missing " + CONVENTION + " [review] on checkout/refund-window" in text, text

    # spec: verification/a-convention-is-checked-on-every-rule-that-follows-it/judge-a-convention-on-one-rule [cli]
    def judge(code, verdict, *more):
        r = subprocess.run([probata, "judge", CONVENTION, verdict, "--method", "review", "--by", "agent", "--reasoning", "read every test and its code", "--offline", *more], text=True, capture_output=True)
        assert r.returncode == code, (more, r.returncode, r.stdout, r.stderr)
        return r.stdout + r.stderr
    said = judge(1, "met")
    assert "pass --on with one of checkout/buyer-completes-purchase, checkout/refund-window" in said, said
    said = judge(1, "met", "--on", "checkout/shipping-price/heavy-parcels")
    assert "does not apply to `checkout/shipping-price/heavy-parcels`" in said, said
    said = judge(0, "unmet", "--on", "checkout/refund-window")
    assert said.startswith("judged " + CONVENTION + " judgment unmet on checkout/refund-window: ") and said.rstrip().endswith("checkout/conventions/tests-of-a-held-payment-give-the-time/review/checkout/refund-window.json"), said
    rows = {r["ref"]: r for r in json.loads(run(1, "status", "--json"))}
    assert rows[CONVENTION]["state"] == "failed", rows[CONVENTION]
    assert {"method": "review", "on": "checkout/refund-window", "state": "failed"} in rows[CONVENTION]["checks"], rows[CONVENTION]
    assert json.loads(judge(0, "met", "--on", "checkout/refund-window", "--json"))["on"] == "checkout/refund-window"
    judge(0, "met", "--on", "checkout/buyer-completes-purchase")
    out = json.loads(run(1, "validate", "--json", "--offline"))
    assert mine(out["items"]) == [], out["items"]
    rows = {r["ref"]: r for r in json.loads(run(0, "status", "--json"))}
    assert rows[CONVENTION]["state"] == "passed", rows[CONVENTION]
    # A change to the tests of one rule reopens the judgment on that rule only.
    test.write_text(tests + "\n// " + "spec: checkout/refund-window [unit]\n#[test]\nfn granted_on_a_given_day() {}\n")
    out = json.loads(run(1, "validate", "--json", "--offline"))
    assert mine(out["items"]) == [("review", "judgment", "stale", "checkout/refund-window")], out["items"]
    test.write_text(tests)
    feature.write_text(original)
print("conventions ok")
PY
