# spec: adapters/read-typed-flows [cli]
"""Tests of the e2e extension: its flow reader, `check` on the deeplink example's two flows, and
its protocol answers. Run: python3 extensions/e2e/test_e2e.py"""

import json
import os
import subprocess
import sys
import unittest
from importlib.machinery import SourceFileLoader
from pathlib import Path

HERE = Path(__file__).parent
EXT = HERE / "probata-e2e"
EXAMPLE = HERE / ".." / ".." / "examples" / "deeplink"
e2e = SourceFileLoader("probata_e2e", str(EXT)).load_module()

HELLO = "myapp://chatbot?source=help_center&message=Hello"
LOGGED_OUT = {
    "session": "loggedOut",
    "open": HELLO,
    "expect": ["Login or sign up", "Chat Support"],
}
ON_TOP = {
    "session": "loggedIn",
    "from": "You",
    "open": HELLO,
    "expect": ["Chat Support"],
    "back to": "Account",
}


def flow(name):
    return e2e.steps_of(e2e.load_yaml((EXAMPLE / "flows" / name).read_text()))


def covered(found):
    return {p: c for p, (c, _) in found.items()}


class FlowReader(unittest.TestCase):
    def test_block_and_flow_forms(self):
        doc = e2e.load_yaml(
            "name: x  # a comment\n"
            "steps:\n"
            "  - open:\n"
            "      clearState: true\n"
            "      args: [\"-AuthToken\", \"${params.token}\"]\n"
            "  - tap: { text: \"Say \\\"hi\\\"\", where: { id: a } }\n"
            "  - type: 'it''s'\n"
            "  - wait: {\n"
            "      textRegex: \"^Chat #\\\\d+\",\n"
            "      timeout: 5s }\n"
        )
        steps = doc["steps"]
        self.assertEqual(steps[0]["open"], {"clearState": True, "args": ["-AuthToken", "${params.token}"]})
        self.assertEqual(steps[1]["tap"], {"text": 'Say "hi"', "where": {"id": "a"}})
        self.assertEqual(steps[2]["type"], "it's")
        self.assertEqual(steps[3]["wait"]["textRegex"], "^Chat #\\d+")

    def test_a_document_that_is_not_a_flow_is_refused(self):
        with self.assertRaises(e2e.Refusal):
            e2e.steps_of(e2e.load_yaml("just: a map\n"))


class Check(unittest.TestCase):
    def test_the_complete_flow_covers_every_property(self):
        found = e2e.check_flow(LOGGED_OUT, flow("chatbot_logged_out.yaml"))
        self.assertEqual(covered(found), {"open": True, "session": True, "expect": True}, found)

    def test_the_flow_without_its_close_and_wait_misses_back_to(self):
        found = e2e.check_flow(ON_TOP, flow("chatbot_on_top.yaml"))
        self.assertEqual(covered(found), {"open": True, "session": True, "from": True, "expect": True, "back to": False}, found)
        self.assertIn("nothing closes what opened", found["back to"][1])

    def test_adding_the_close_and_the_wait_covers_back_to(self):
        steps = flow("chatbot_on_top.yaml") + [("tap", {"id": "close"}), ("wait", {"text": "Account"})]
        self.assertTrue(e2e.check_flow(ON_TOP, steps)["back to"][0])
        # A close with no wait after it is still a gap.
        steps = flow("chatbot_on_top.yaml") + [("tap", {"id": "close"})]
        self.assertIn("no wait for \"Account\"", e2e.check_flow(ON_TOP, steps)["back to"][1])

    def test_each_property_fails_on_its_own(self):
        steps = flow("chatbot_logged_out.yaml")
        self.assertFalse(e2e.check_flow(dict(LOGGED_OUT, session="loggedIn"), steps)["session"][0])
        found = e2e.check_flow(dict(LOGGED_OUT, open="myapp://chatbot"), steps)["open"]
        self.assertEqual(found, (False, "the flow opens myapp://chatbot?source=help_center&message=Hello, not myapp://chatbot"))
        swapped = dict(LOGGED_OUT, expect=["Chat Support", "Login or sign up"])
        self.assertFalse(e2e.check_flow(swapped, steps)["expect"][0], "the texts must appear in order")
        self.assertFalse(e2e.check_flow(dict(LOGGED_OUT, **{"from": "Profile"}), steps)["from"][0])
        # The logged-in flow launches with an AuthToken: a loggedOut rule is not covered by it.
        self.assertFalse(e2e.check_flow(dict(ON_TOP, session="loggedOut"), flow("chatbot_on_top.yaml"))["session"][0])

    def test_open_must_be_an_absolute_link_with_a_scheme(self):
        steps = flow("chatbot_logged_out.yaml")
        for bad, why in [("chatbot?message=Hello", "it has no scheme"), ("myapp://chatbot?message=Hello World", "it holds a space")]:
            covered, detail = e2e.check_flow(dict(LOGGED_OUT, open=bad), steps)["open"]
            self.assertFalse(covered, bad)
            self.assertIn(why, detail)
        self.assertEqual(e2e.link_problem("https://example.com/x"), None)


def ask(request, cwd=EXAMPLE):
    request = dict(request, protocol="probata.extension/1")
    p = subprocess.run([sys.executable, str(EXT)], input=json.dumps(request), capture_output=True, text=True, cwd=cwd)
    return p.returncode, json.loads(p.stdout)


def evidence(*names):
    return [{"path": f"flows/{n}", "content": (EXAMPLE / "flows" / n).read_text()} for n in names]


class Protocol(unittest.TestCase):
    def test_describe(self):
        code, out = ask({"request": "describe", "config": {"command": ["tools/fake-mav"]}})
        self.assertEqual(code, 0, out)
        self.assertEqual(out["protocol"], "probata.extension/1")
        props = {p["name"]: (p["type"], p["required"]) for p in out["types"][0]["properties"]}
        self.assertEqual(props["session"], ("enum{loggedIn, loggedOut}", True))
        self.assertEqual(props["back to"], ("Text", False))
        self.assertEqual(props["open"], ("Text", True))
        self.assertEqual(out["types"][0]["adequate"], "optional", "check decides every property")

    def test_check_names_the_rule_it_was_asked_about(self):
        rule = {"id": "c/opens-on-top", "properties": ON_TOP}
        code, out = ask({"request": "check", "config": {}, "rule": rule, "evidence": evidence("chatbot_on_top.yaml")})
        self.assertEqual(code, 0, out)
        self.assertEqual(out["rule"], "c/opens-on-top")
        self.assertEqual(out["inputs"], ["flows/chatbot_on_top.yaml"])
        self.assertEqual([f["property"] for f in out["findings"] if not f["covered"]], ["back to"])

    def test_run_through_mav(self):
        rule = {"id": "c/r", "properties": LOGGED_OUT}
        req = {"request": "run", "config": {"command": ["tools/fake-mav"]}, "rule": rule, "evidence": evidence("chatbot_logged_out.yaml"), "params": {"udid": "U"}}
        code, out = ask(req)
        self.assertEqual((code, out["passed"], out["inputs"]), (0, True, ["flows/chatbot_logged_out.yaml"]), out)
        code, out = ask(dict(req, config={"command": ["false"]}))
        self.assertEqual((code, out["passed"]), (0, False), out)

    def test_errors_exit_non_zero_with_an_error(self):
        code, out = ask({"request": "describe", "config": {"colour": "red"}})
        self.assertEqual(code, 1)
        self.assertIn("unknown setting `colour`", out["error"])
        code, out = ask({"request": "dance"})
        self.assertEqual(code, 1)
        self.assertIn("unknown request", out["error"])


if __name__ == "__main__":
    os.chdir(HERE)
    unittest.main(verbosity=1)
