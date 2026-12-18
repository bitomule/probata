#!/usr/bin/env bash
# Run with the repository or its Bazel runfiles as cwd.
set -euo pipefail
unset BUILD_WORKING_DIRECTORY GIT_DIR GIT_INDEX_FILE GIT_WORK_TREE
python3 -I - "$1" <<'PY'
import io
import json
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

binary = Path(sys.argv[1]).absolute()
spec = '''@unit
Feature: Shop

  Scenario: Receipt
    When an order is paid
    Then Show the total.

  Rule: Price
    When: see { [[testing/device]] and [[Order/pay]] and [[price/heavy]]
    Then: shipping is priced

    Scenario: Heavy
      When over 30 kg
      Then charge 12 €
'''
shop_toml = '''depends = ["testing"]

[machine.Order]
verify = ["unit"]
states = ["placed*", "paid!"]
transitions = [{ event = "pay", from = "placed", to = "paid", guard = "payment cleared" }]
'''
project = "[method.unit]\n"
vocabulary = '''Feature: Testing
'''
vocabulary_toml = '''[term.device]
says = "A handset."
'''
alternate_feature = '''@unit
Feature: Testing

  Scenario: Pairing
    When a [[device]] pairs
    Then it is listed
'''


def rpc(root, messages):
    frames = []
    for msg in messages:
        body = json.dumps(dict(msg, jsonrpc="2.0"), ensure_ascii=False).encode()
        frames.append(f"Content-Length: {len(body)}\r\n\r\n".encode() + body)
    p = subprocess.run([binary, "lsp"], cwd=root, input=b"".join(frames),
                       capture_output=True)
    assert p.returncode == 0, (p.returncode, p.stderr)
    stream = io.BytesIO(p.stdout)
    results, published = {}, {}
    notices = {}
    while stream.tell() < len(p.stdout):
        headers = {}
        while True:
            line = stream.readline()
            if line == b"\r\n":
                break
            key, val = line.decode().split(":", 1)
            headers[key.lower()] = val.strip()
        msg = json.loads(stream.read(int(headers["content-length"])))
        assert msg["jsonrpc"] == "2.0" and "error" not in msg, msg
        if msg.get("method") == "textDocument/publishDiagnostics":
            params = msg["params"]
            notices[params["uri"]] = params["diagnostics"]
        elif "id" in msg:
            key = msg["id"]
            assert key not in results, msg
            results[key] = msg["result"]
            published[key], notices = notices, {}
    assert set(results) == {m["id"] for m in messages if "id" in m}, (results, p.stderr)
    return results, published


def position(prefix):
    return {"line": prefix.count("\n"), "character": len(prefix.split("\n")[-1].encode("utf-16-le")) // 2}


def session(root):
    main = root / "main"
    nested = main / "other"
    (main / "shop").mkdir(parents=True)
    (main / "two words").mkdir()
    (nested / "testing").mkdir(parents=True)
    (main / "probata.toml").write_text(project)
    shop = main / "shop" / "shop.feature"
    shop.write_text(spec)
    shop_config = main / "shop" / "shop.toml"
    shop_config.write_text(shop_toml)
    (main / "two words" / "two words.feature").write_text(vocabulary)
    terms = main / "two words" / "two words.toml"
    terms.write_text(vocabulary_toml)
    (nested / "probata.toml").write_text(project)
    alternate = nested / "testing" / "testing.feature"
    alternate.write_text(alternate_feature)
    alternate_terms = nested / "testing" / "testing.toml"
    alternate_terms.write_text(vocabulary_toml.replace("A handset.", "A tablet.") + '\n[term.spare]\nsays = "Unused."\n')
    draft = root / "draft é.feature"
    draft_config = root / "draft é.toml"
    (root / "probata.toml").write_text(project)
    (root / "words.feature").write_text(vocabulary)
    neighbour = root / "words.toml"
    neighbour.write_text(vocabulary_toml.replace("A handset.", "A laptop."))
    messages = []

    def send(method, params=None, key=None):
        msg = {"method": method, "params": params}
        if key is not None:
            msg["id"] = key
        messages.append(msg)

    def query(key, method, before="", path=shop, text=spec):
        prefix = text[:text.index(before) + len(before)]
        send("textDocument/" + method, {"textDocument": {"uri": path.as_uri()},
             "position": position(prefix), "options": {"tabSize": 8, "insertSpaces": False}}, key)

    def notify(method, path=shop, **extra):
        document = {"uri": path.as_uri()}
        if method == "didChange":
            document["version"] = 2
        send("textDocument/" + method, {"textDocument": document, **extra})

    broken = 'Feature: Shop\n  Scenario: x\n    When a\n    not gherkin 😀'

    def opened(path, text=broken):
        send("textDocument/didOpen", {"textDocument": {"uri": path.as_uri(),
             "version": 1, "languageId": "feature", "text": text}})

    send("initialize", {"capabilities": {}, "rootUri": nested.as_uri(),
         "workspaceFolders": [{"uri": root.as_uri(), "name": "demo"}],
         "initializationOptions": {"roots": ["main", "main/other"]}}, "start")
    send("initialized", {})
    query("term", "hover", "testing/dev")
    query("nested", "hover", "[[dev", alternate, alternate_feature)
    query("location", "definition", "testing/dev")
    query("pay", "hover", "Order/pa")
    query("price/heavy", "hover", "[[price/hea")
    query("unknown", "definition", "the tot")
    query("unsupported", "references")
    query("formatting", "formatting")
    for key, prefix in {"tags": "@", "keys": "Rule: Price\n    ", "refs": "[["}.items():
        query(key, "completion", prefix)
    opened(shop)
    query("broken", "hover")
    notify("didChange", contentChanges=[{"text": "broken"}, {"text": spec}])
    query("fixed", "hover", "testing/dev")
    notify("didSave")
    query("saved", "hover", "testing/dev")
    notify("didClose")
    query("closed", "hover", "testing/dev")
    opened(draft, spec)
    opened(draft_config, shop_toml)
    query("local", "definition", "testing/dev", draft)
    query("neighbour", "hover", "testing/dev", draft)
    notify("didChange", draft, contentChanges=[{"text": broken}])
    query("outside", "hover", path=draft)
    notify("didClose", draft)
    notify("didClose", draft_config)
    query("cleared", "hover")
    send("workspace/didChangeWatchedFiles", {"changes": [{"type": 2, "uri": shop.as_uri()}]})
    query("watched", "hover")
    send("shutdown", key="shutdown")
    send("exit")
    result, diags = rpc(root, messages)

    # spec: clients/authors-can-edit-specs-and-follow-references-in-their-editor/edits-and-diagnostics-stay-in-the-right-workspace/language-server-session [cli]
    caps = result["start"]["capabilities"]
    assert caps["textDocumentSync"] == {"change": 1, "openClose": True, "save": True}
    assert all(caps[x + "Provider"] for x in ["hover", "definition"])
    assert "documentFormattingProvider" not in caps
    assert set(caps["completionProvider"]["triggerCharacters"]) == set("@: [/")
    assert result["unsupported"] is None and result["formatting"] is None and result["shutdown"] is None

    # spec: clients/authors-can-edit-specs-and-follow-references-in-their-editor/edits-and-diagnostics-stay-in-the-right-workspace/independent-spec-workspaces [cli]
    assert set(diags["term"]) == {p.as_uri() for p in (shop, shop_config, terms, alternate, alternate_terms,
                                                       main / "two words" / "two words.feature",
                                                       main / "probata.toml", nested / "probata.toml")}, diags["term"]
    assert "A tablet." in result["nested"]["contents"]["value"]
    assert "A handset." in result["term"]["contents"]["value"]
    assert result["closed"] == result["term"]
    assert result["local"]["uri"] == neighbour.as_uri()
    assert "A laptop." in result["neighbour"]["contents"]["value"]
    assert not any(d["severity"] == 1 for d in diags["local"][draft.as_uri()]), diags["local"]
    assert not draft.exists() and draft.as_uri() in diags["outside"]

    # spec: clients/authors-can-edit-specs-and-follow-references-in-their-editor/edits-and-diagnostics-stay-in-the-right-workspace/fresh-diagnostics [cli]
    assert any(d["severity"] == 2 and d["code"] == "W107"
               for d in diags["term"][alternate_terms.as_uri()]), diags["term"]
    for key, path in [("broken", shop), ("outside", draft)]:
        problems = diags[key][path.as_uri()]
        error = next(d for d in problems if d["severity"] == 1)
        assert error["source"] == "probata" and error["code"] == "G001" and error["message"], error
        start, end = [error["range"][part] for part in ("start", "end")]
        # The Gherkin reader puts its parse error on the offending line or the one after it.
        assert start["line"] == end["line"] and start["line"] in (3, 4) and start["character"] < end["character"], error
    assert diags["cleared"][draft.as_uri()] == []
    for key in ["fixed", "saved", "watched"]:
        assert not any(d["severity"] == 1 for d in diags[key][shop.as_uri()]), diags[key]
    assert shop.read_text() == spec

    # spec: clients/authors-can-edit-specs-and-follow-references-in-their-editor/authors-can-discover-valid-fields-and-jump-to-their-definitions/navigate-symbols [cli]
    point = {"line": 0, "character": 0}
    assert result["location"] == {"uri": terms.as_uri(), "range": {"start": point, "end": point}}
    assert result["unknown"] is None
    for key, fragments in {"term": ["testing/device"], "pay": ["placed -> paid", "payment cleared"],
                           "price/heavy": ["over 30 kg", "charge 12 €"]}.items():
        contents = result[key]["contents"]
        assert contents["kind"] == "markdown" and all(x in contents["value"] for x in fragments), contents

    def suggestions(key):
        reply = result[key]
        assert reply["isIncomplete"] is False
        return {x["label"]: (x["kind"], x["detail"]) for x in reply["items"]}

    # spec: clients/authors-can-edit-specs-and-follow-references-in-their-editor/authors-can-discover-valid-fields-and-jump-to-their-definitions/contextual-completion [cli]
    assert suggestions("tags")["decision:"] == (14, "keyword") and suggestions("tags")["unit"][1] == "verification method"
    assert set(suggestions("keys")) == {"Rests on:", "Applies to:", "Criteria:", "Crosses:", "Assets:", "Evidence:", "When:", "Then:"}
    assert {"price/heavy", "Order/pay", "testing/device"} <= suggestions("refs").keys()


with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp).resolve()
    session(root)
    # spec: clients/authors-can-edit-specs-and-follow-references-in-their-editor/authors-can-discover-valid-fields-and-jump-to-their-definitions/complete-project-methods [cli]
    standalone = root / "titled"
    for folder in ("tools/adr", "demo/adr"):
        (standalone / folder).mkdir(parents=True)
    declarations = standalone / "probata.toml"
    declarations.write_text("[method.cli]\n\n[method.snapshot]\n\n[method.manual]\n")
    (standalone / "tools/tools.feature").write_text("Feature: Tools\n")
    (standalone / "tools/adr/track.md").write_text("---\ntitle: Keep records\n---\nTrace results.\n")
    (standalone / "demo/demo.toml").write_text('depends = ["tools"]\n')
    (standalone / "demo/adr/first.md").write_text("---\ntitle: Use tools\n---\nTools help.\n")
    adr_next = standalone / "demo/adr/next.md"
    adr_next.write_text("---\ntitle: Use new tools\nsupersedes: first\n---\nMarkdown { # a body\n")
    target = standalone / "demo/demo.feature"
    doc = {"uri": target.as_uri()}
    titled = '''@cli @snapshot @manual
Feature: Demo

  Scenario: Show help
    Rests on: next
    Rests on: tools/track
    When 👁 Requested { #
    Then Offer help 👁 see [[show-help]]
'''
    target.write_text(titled)

    def at(key, method, prefix):
        before = titled[:titled.index(prefix) + len(prefix)]
        return {"id": key, "method": "textDocument/" + method,
                "params": {"textDocument": doc, "position": position(before)}}

    def change(version, text):
        return {"method": "textDocument/didChange", "params": {
            "textDocument": {**doc, "version": version}, "contentChanges": [{"text": text}]}}

    bad = 'Feature: Demo\n  Scenario: x\n    When a\n    😀 not gherkin\n    😀 nor this'
    result, diags = rpc(root, [
        {"id": 0, "method": "initialize", "params": {"capabilities": {}, "rootUri": standalone.as_uri()}},
        {"method": "initialized", "params": {}},
        {"method": "textDocument/didOpen", "params": {"textDocument": {**doc, "version": 1, "languageId": "feature", "text": titled}}},
        at("standing", "completion", "Rests on: "),
        at("support", "definition", "Rests on: ne"),
        at("keys", "completion", "Scenario: Show help\n    "),
        at("tags", "completion", "@cli @"),
        at("method", "definition", "@cl"),
        at("manual", "hover", "@snapshot @manu"),
        at("ref", "hover", "[[show"),
        at("refs", "completion", "[["),
        change(2, bad),
        {"id": "bad", "method": "textDocument/hover", "params": {"textDocument": doc, "position": {"line": 0, "character": 0}}},
        {"id": 2, "method": "shutdown"},
        {"method": "exit"},
    ])

    def labels(key):
        return {x["label"] for x in result[key]["items"]}

    assert labels("keys") == {"Rests on:", "Applies to:", "Criteria:", "Crosses:", "Assets:", "Evidence:"}, labels("keys")
    assert {"cli", "snapshot", "manual"} <= labels("tags") and {"decision:", "id:", "spec:"} <= labels("tags")
    assert result["method"]["uri"] == declarations.as_uri()
    assert result["method"]["range"]["start"] == {"line": 0, "character": 0}
    assert "reminder" in result["manual"]["contents"]["value"].lower()
    hover = result["ref"]["contents"]["value"]
    assert all(t in hover for t in ["Show help", "Requested", "Offer help", "cli, snapshot, manual"]), hover
    # spec: clients/reviewers-can-inspect-changes-and-their-evidence-offline/read-architecture-decisions [cli]
    assert labels("standing") == {"next", "tools/track"}, labels("standing")
    assert result["support"]["uri"] == adr_next.as_uri()
    assert result["support"]["range"]["start"] == {"line": 0, "character": 0}
    exported = json.loads(subprocess.check_output([binary, "view"], cwd=standalone))
    # spec: clients/authors-can-edit-specs-and-follow-references-in-their-editor/edits-and-diagnostics-stay-in-the-right-workspace/utf16-editor-positions [cli]
    assert "show-help" in labels("refs")
    issue = next(e for e in diags["bad"][target.as_uri()] if e["code"] == "G001")
    line = issue["range"]["start"]["line"]
    assert line in (3, 4) and issue["range"]["start"]["character"] == 0, issue
    assert issue["range"]["end"] == position(bad.split("\n")[line][:0] + "\n" * line + bad.split("\n")[line]), issue


# spec: clients/authors-can-edit-specs-and-follow-references-in-their-editor/editor-registration [cli]
editor = Path("editors/vscode")
package = json.loads((editor / "package.json").read_text())
assert package["activationEvents"] == ["workspaceContains:**/*.feature"]
assert (editor / package["main"]).is_file()
assert "vscode-languageclient" in package["dependencies"]
contrib = package["contributes"]
assert "languages" not in contrib and "grammars" not in contrib and "configurationDefaults" not in contrib
options = contrib["configuration"]["properties"]
assert options["probata.path"]["default"] == ""
assert options["probata.roots"]["default"] == [] and options["probata.roots"]["items"]["type"] == "string"
assert '"**/*.feature"' in (editor / package["main"]).read_text()
assert not (editor / "syntaxes").exists() and not (editor / "language-configuration.json").exists()

# spec: clients/reviewers-can-inspect-changes-and-their-evidence-offline/offline-renderer-inputs [cli]
web = Path("renderers/web")
for page, name in [("index", "views"), ("review", "graph")]:
    html = (web / (page + ".html")).read_text()
    assert f'window.PROBATA_{name.upper()}' in html and f"probata.{name}/0" in html
    assert re.findall(r'<script\b[^>]*\bsrc="([^"]+)"', html) == [name + ".js"]
    assert 'type="file"' in html and 'addEventListener("drop"' in html
    assert not re.search(r'<(?:link|script)\b[^>]+(?:src|href)="https?://', html)
graph = json.loads((web / "sample/graph.json").read_text())
assert graph["schema"] == "probata.graph/0"
components = {c["id"] for c in graph["components"]}
tests = {t["file"] for t in graph["tests"]}
assert all(r["component"] in components and set(r["tests"]) <= tests for r in graph["rules"])
assert any(r["change"] == "changed" and r["was"] for r in graph["rules"])
assert {"tests", "judgements"} <= graph["against"]["reopens"].keys()

# spec: clients/reviewers-can-inspect-changes-and-their-evidence-offline/read-method-contracts [cli]
# spec: clients/reviewers-can-inspect-changes-and-their-evidence-offline/inspect-method-evidence [cli]
# Execute the actual inline programs. A tiny DOM receives the rendered HTML.
engine = ["node"] if shutil.which("node") else ["osascript", "-l", "JavaScript"]
dom = """
const localStorage = {getItem: () => null};
const elements = {};
const noop = () => {};
const document = {
  addEventListener: noop,
  getElementById: id => elements[id] ??= {classList: {toggle: noop}}
};
const window = {}, location = {hash: ""}, addEventListener = noop, scrollTo = noop;
function expect(html, ...pieces) {
  for (const piece of pieces) if (!html.includes(piece)) throw Error("missing " + piece + " from " + html);
}
const component = {id:"demo", rules:1, machines:0};
const record = {
  id:"help", component:"demo", ref:"demo/help", title:"Show help", view:"rule",
  properties:{when:"Tap <help>", then:"See tips", verify:["cli","manual","snapshot","ui"]},
  tests:["common.sh"], state:"stale", change:"changed", was:{properties:{when:"Tap <help>", then:"See docs", verify:["cli"]}}
};
const decisionRecord = {view:"decision", title:"Use shots",
  body:"Keep <screenshots>", ref:"demo/photos", component:"demo", status:"accepted",
  supersedes:"demo/previous", rested_on_by:[]};
"""
checks = {
    "index": """
render(project, "demo");
expect(elements.main.innerHTML, "Show help", "Requested", "Offer help", "cli", "snapshot", "manual",
       "Rests on", "tools/track", "Use new tools", "Markdown { # a body", "Supersedes demo/first", "Superseded by demo/next");
const methodsStart = elements.main.innerHTML.split("<b>Verify</b>").pop();
if (!/cli.*snapshot.*manual/.test(methodsStart)) throw Error("verification order changed");
render({schema:"probata.views/0", components:[component], views:[record, decisionRecord]});
expect(elements.main.innerHTML, "Show help", "Tap &lt;help&gt;", "See tips", "cli", "snapshot", "manual",
       "Keep &lt;screenshots&gt;", "demo/previous");
""",
    "review": """
const methods = [
  {rule:record.ref, method:"cli", runner:"run.sh", lines:[3,7], state:"valid",
   artifacts:[{path:"a <b>.png",digest:"hash-one",available:true}]},
  {rule:record.ref, method:"snapshot", runner:null, lines:[11], state:"stale",
   artifacts:[{path:"old.png",digest:"hash-two",available:false},{path:null,digest:"hash-three",available:false}]},
  {rule:"demo/other", method:"cli", runner:"foreign", lines:[17], state:"valid",
   artifacts:[{path:"private.png",available:true}]}
];
accept({schema:"probata.graph/0", components:[component], rules:[record], events:[],
        decisions:[decisionRecord], tests:[{file:"common.sh", methods}]});
location.hash="#/rules";
render();
expect(elements.main.innerHTML, "Show help", "Tap &lt;help&gt;", "See tips", "cli, manual, snapshot, ui",
       "Keep &lt;screenshots&gt;", "demo/previous");
location.hash="#/r/demo/help";
render();
const detail = elements.main.innerHTML;
expect(detail, "Show help", "Tap &lt;help&gt;", "See tips", "common.sh:3, 7", "run.sh", "test passed",
       "common.sh:11", "no runner", "stale", "a &lt;b&gt;.png", " · available", "hash-one",
       "old.png", "unavailable", "hash-two", "Check by hand", "No linked test for this method",
       "docs", "verify");
if (/private.png|foreign|<help>|<b>\\.png/.test(detail)) throw Error("cross-rule or unescaped data");
const [,cli,manual,snapshot,ui] = detail.split('<div class="proof">');
expect(cli, "<b>cli</b>", "common.sh:3, 7", "run.sh", "test passed", "hash-one");
expect(snapshot, "<b>snapshot</b>", "common.sh:11", "no runner", "stale", "hash-two", "path unavailable", "hash-three");
expect(manual, "<b>manual</b>", "Check by hand");
expect(ui, "<b>ui</b>", "No linked test");
if (cli.includes("hash-two") || snapshot.includes("hash-one")) throw Error("evidence leaked between methods");
delete methods[0].artifacts;
expect(detailView("demo/help"), "common.sh:3, 7");
""",
}
for page, check in checks.items():
    html = (web / (page + ".html")).read_text()
    script, = re.findall(r"<script>(.*?)</script>", html, re.S)
    code = "(() => {\nconst project = " + json.dumps(exported) + ";\n" + dom + script + check + "\n})();"
    subprocess.run(engine, input=code, text=True, check=True)

# spec: clients/a-second-agent-can-challenge-the-evidence-before-accepting-a-rule/validation-skill-interface [cli]
skill = Path("skills/probata-validation/SKILL.md").read_text()
_, header, body = skill.split("---\n", 2)
assert re.search(r"^name: probata-validation$", header, re.M)
assert re.search(r"^description: .+", header, re.M)
for kind in ["untested", "unrun", "test", "judgment", "manual", "composition"]:
    assert re.search(r"^\| `" + kind + r"` \| .+", body, re.M), kind
assert body.index("probata validate") < body.index("probata validate --all") < body.index("probata judge") < body.rindex("probata validate")
assert "probata verify" not in body
commands = [s for s in body.replace("\\\n", "").splitlines() if s.startswith("probata judge")]
for kind in ["adequate", "composition"]:
    cmd, = [c for c in commands if "--kind " + kind in c]
    assert "--reasoning" in cmd and "--nearest-wrong" in cmd and "met|unmet" in cmd
PY
