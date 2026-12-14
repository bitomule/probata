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
spec = '''component shop;
depends on testing;
method unit;

rule "Price" {
  when: "see { [[testing/device]] and [[Order/pay]] and [[price/heavy]]"  # }
  then: "shipping is priced"
  verify: [unit]

  rule "Heavy" {
    when: "over 30 kg"
    then: "charge 12 €"
    verify: [unit]
  }
}
rule "Receipt" {
  when: "an order is paid"
  then: "Show the total."
  verify: [unit]
}
machine Order {
  verify: [unit];
  states placed*, paid!;
  pay: placed -> paid [payment cleared];
}
'''
vocabulary = '''component testing;

term device {
  says "A handset.";
}
'''


def rpc(root, messages):
    frames = []
    for msg in messages:
        body = json.dumps(dict(msg, jsonrpc="2.0"), ensure_ascii=False).encode()
        frames.append(f"Content-Length: {len(body)}\r\n\r\n".encode() + body)
    p = subprocess.run([binary, "lsp"], cwd=root, input=b"".join(frames),
                       capture_output=True, timeout=15)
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
    nested.mkdir(parents=True)
    shop = main / "shop.probata"
    shop.write_text(spec)
    terms = main / "two words.probata"
    terms.write_text(vocabulary)
    alternate = nested / "types.probata"
    alternate.write_text(vocabulary.replace("A handset.", "A tablet."))
    draft = root / "draft é.probata"
    neighbour = root / "words.probata"
    neighbour.write_text(vocabulary.replace("A handset.", "A laptop."))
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

    broken = 'component shop;\nterm x { says "bad'

    def opened(path, text=broken):
        send("textDocument/didOpen", {"textDocument": {"uri": path.as_uri(),
             "version": 1, "languageId": "probata", "text": text}})

    send("initialize", {"capabilities": {}, "rootUri": nested.as_uri(),
         "workspaceFolders": [{"uri": root.as_uri(), "name": "demo"}],
         "initializationOptions": {"roots": ["main", "main/other"]}}, "start")
    send("initialized", {})
    query("term", "hover", "testing/dev")
    query("nested", "hover", "term dev", alternate, vocabulary)
    query("location", "definition", "testing/dev")
    query("pay", "hover", "Order/pa")
    query("price/heavy", "hover", "[[price/hea")
    query("unknown", "definition", "the tot")
    query("unsupported", "references")
    for key, prefix in {
        "top": "", "states": "pay: ", "refs": "[[", "depends": "depends on ",
        "machineVerify": "Order {\n  verify: [",
    }.items():
        query(key, "completion", prefix)
    opened(shop)
    query("broken", "formatting")
    notify("didChange", contentChanges=[{"text": "broken"}, {"text": 'component  shop ;\nterm receipt { says "ok"; }\n'}])
    query("fixed", "formatting")
    notify("didSave")
    query("saved", "formatting")
    notify("didClose")
    query("closed", "hover", "testing/dev")
    opened(draft, spec)
    query("local", "definition", "testing/dev", draft)
    query("neighbour", "hover", "testing/dev", draft)
    notify("didChange", draft, contentChanges=[{"text": broken}])
    query("outside", "formatting", path=draft)
    notify("didClose", draft)
    query("cleared", "hover")
    send("workspace/didChangeWatchedFiles", {"changes": [{"type": 2, "uri": shop.as_uri()}]})
    query("watched", "hover")
    send("shutdown", key="shutdown")
    send("exit")
    result, diags = rpc(root, messages)

    # spec: clients/authors-can-edit-specs-and-follow-references-in-their-editor/edits-and-diagnostics-stay-in-the-right-workspace/language-server-session [cli]
    caps = result["start"]["capabilities"]
    assert caps["textDocumentSync"] == {"change": 1, "openClose": True, "save": True}
    assert all(caps[x + "Provider"] for x in ["hover", "definition", "documentFormatting"])
    assert set(caps["completionProvider"]["triggerCharacters"]) == set(" :|/[,")
    assert result["unsupported"] is None and result["shutdown"] is None

    # spec: clients/authors-can-edit-specs-and-follow-references-in-their-editor/edits-and-diagnostics-stay-in-the-right-workspace/independent-spec-workspaces [cli]
    assert set(diags["term"]) == {p.as_uri() for p in (shop, terms, alternate)}, diags["term"]
    assert "A tablet." in result["nested"]["contents"]["value"]
    assert "A handset." in result["term"]["contents"]["value"]
    assert result["closed"] == result["term"]
    assert result["local"]["uri"] == neighbour.as_uri()
    assert "A laptop." in result["neighbour"]["contents"]["value"]
    assert not any(d["severity"] == 1 for d in diags["local"][draft.as_uri()]), diags["local"]
    assert not draft.exists() and draft.as_uri() in diags["outside"]

    # spec: clients/authors-can-edit-specs-and-follow-references-in-their-editor/edits-and-diagnostics-stay-in-the-right-workspace/fresh-diagnostics [cli]
    assert any(d["severity"] == 2 and d["code"] == "W107"
               for d in diags["term"][alternate.as_uri()]), diags["term"]
    for key, path in [("broken", shop), ("outside", draft)]:
        problems = diags[key][path.as_uri()]
        error = next(d for d in problems if d["severity"] == 1)
        assert error["source"] == "probata" and error["code"].startswith("P") and error["message"], error
        start, end = [error["range"][part] for part in ("start", "end")]
        assert start["line"] == end["line"] == 1 and start["character"] < end["character"], error
    assert diags["cleared"][draft.as_uri()] == []
    for key in ["fixed", "saved", "watched"]:
        assert not any(d["severity"] == 1 for d in diags[key][shop.as_uri()]), diags[key]

    # spec: clients/authors-can-edit-specs-and-follow-references-in-their-editor/edits-and-diagnostics-stay-in-the-right-workspace/editor-formatting [cli]
    assert result["broken"] is None
    edit, = result["fixed"]
    assert edit["newText"] == 'component shop;\n\nterm receipt {\n  says "ok";\n}\n', edit
    assert edit["range"]["start"] == position("") and edit["range"]["end"]["line"] >= 2
    assert result["saved"] == result["fixed"] and shop.read_text() == spec

    # spec: clients/authors-can-edit-specs-and-follow-references-in-their-editor/authors-can-discover-valid-fields-and-jump-to-their-definitions/navigate-symbols [cli]
    point = {"line": 2, "character": 0}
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
    assert suggestions("top")["rule"] == (14, "keyword")
    assert {"price/heavy", "Order/pay", "testing/device"} <= suggestions("refs").keys()
    assert set(suggestions("depends")) == {"testing"}
    assert set(suggestions("states")) == {"placed", "paid"}
    assert set(suggestions("machineVerify")) == {"unit"}


with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp).resolve()
    session(root)
    # spec: clients/authors-can-edit-specs-and-follow-references-in-their-editor/edits-and-diagnostics-stay-in-the-right-workspace/method-rules-in-the-editor [cli]
    standalone = root / "titled"
    standalone.mkdir()
    target = standalone / "rule.probata"
    target.write_text('component demo;\nmethod cli;\nrule "Show help" {\nwhen: "Requested"\nthen: "Show help"\nverify: [cli]\n}\n')
    doc = {"uri": target.as_uri()}
    result, diags = rpc(root, [
        {"id": 0, "method": "initialize", "params": {"capabilities": {}, "rootUri": standalone.as_uri()}},
        {"method": "initialized", "params": {}},
        {"id": 1, "method": "textDocument/formatting", "params": {"textDocument": doc, "options": {"tabSize": 2, "insertSpaces": True}}},
        {"id": 2, "method": "shutdown"},
        {"method": "exit"},
    ])
    assert diags[1] == {target.as_uri(): []}, diags
    assert '  when: "Requested"\n  then: "Show help"\n  verify: [cli]' in result[1][0]["newText"]


    # spec: clients/authors-can-edit-specs-and-follow-references-in-their-editor/authors-can-discover-valid-fields-and-jump-to-their-definitions/complete-project-methods [cli]
    declarations = standalone / "methods.probata"
    declarations.write_text("component tools;\nmethod cli;\nmethod snapshot;\nmethod manual;\n"
                            'adr track { title: "Keep records" body: "Trace results." }\n')
    titled = '''component demo;
depends on tools;
rule "Show help" {
  when: "👁 Requested { #"
  then: "Offer help"
  verify: [cli, snapshot, manual]
  rests on: ["next", "tools/track"]
}
adr first { title: "Use tools" body: "Tools help." }
adr next {
  title: "Use new tools"
  body: """
Markdown { # a body
"""
  supersedes: "first"
}
term cli { says "🙂🙂🙂🙂🙂🙂🙂🙂🙂🙂 [[show-help]]"; }'''
    target.write_text(titled)

    def at(key, method, prefix):
        before = titled[:titled.index(prefix) + len(prefix)]
        return {"id": key, "method": "textDocument/" + method,
                "params": {"textDocument": doc, "position": position(before)}}

    def change(version, text):
        return {"method": "textDocument/didChange", "params": {
            "textDocument": {**doc, "version": version}, "contentChanges": [{"text": text}]}}

    bad = 'component demo;\nterm x { says "😀"; } }'
    result, diags = rpc(root, [
        {"id": 0, "method": "initialize", "params": {"capabilities": {}, "rootUri": standalone.as_uri()}},
        {"method": "initialized", "params": {}},
        {"method": "textDocument/didOpen", "params": {"textDocument": {**doc, "version": 1, "languageId": "probata", "text": titled}}},
        at("standing", "completion", "rests on: ["),
        at("support", "definition", 'rests on: ["ne'),
        at("done", "completion", '"tools/track"]'),
        at("adr", "completion", "adr next {"),
        at("replacement", "completion", "  supersed"),
        at("adrJump", "definition", 'supersedes: "fir'),
        at("keys", "completion", 'rule "Show help" {\n  '),
        at("left", "completion", "  ver"),
        at("choices", "completion", "verify: ["),
        at("more", "completion", "verify: [cli, "),
        at("method", "definition", "verify: [cl"),
        at("manual", "hover", "snapshot, manu"),
        at("title", "hover", 'rule "Show'),
        at("ref", "hover", "[[show"),
        at("refs", "completion", "[["),
        {"id": "layout", "method": "textDocument/formatting", "params": {"textDocument": doc}},
        change(2, bad),
        {"id": "bad", "method": "textDocument/formatting", "params": {"textDocument": doc}},
        {"id": 2, "method": "shutdown"},
        {"method": "exit"},
    ])

    def labels(key):
        return {x["label"] for x in result[key]["items"]}

    assert labels("keys") == {"given:", "when:", "then:", "examples:", "verify:", "criteria:", "evidence:", "assets:", "crosses:", "rests on:"}, labels("keys")
    assert labels("left") == {"given:", "examples:", "verify:", "criteria:", "evidence:", "assets:", "crosses:", "rests on:"}, labels("left")
    assert labels("choices") == {"cli", "snapshot", "manual"}
    assert labels("more") == {"snapshot", "manual"}
    assert result["method"]["uri"] == declarations.as_uri()
    assert result["method"]["range"]["start"] == {"line": 1, "character": 0}
    assert "reminder" in result["manual"]["contents"]["value"].lower()
    hover = result["title"]["contents"]["value"]
    assert all(t in hover for t in ["Show help", "Requested", "Offer help", "cli, snapshot, manual"]), hover
    # spec: clients/reviewers-can-inspect-changes-and-their-evidence-offline/read-architecture-decisions [cli]
    assert labels("standing") == {'"next"', '"tools/track"'}, labels("standing")
    assert result["support"]["range"]["start"] == {"line": 9, "character": 0}
    assert labels("done") == {"given:", "examples:", "criteria:", "evidence:", "assets:", "crosses:"}, labels("done")
    assert labels("adr") == {"title:", "body:", "supersedes:"}
    assert labels("replacement") == {"supersedes:"}
    assert result["adrJump"]["range"]["start"] == {"line": 8, "character": 0}
    exported = json.loads(subprocess.check_output([binary, "view"], cwd=standalone, timeout=15))
    # spec: clients/authors-can-edit-specs-and-follow-references-in-their-editor/edits-and-diagnostics-stay-in-the-right-workspace/utf16-editor-positions [cli]
    assert result["ref"] == result["title"] and "show-help" in labels("refs")
    assert result["layout"][0]["range"]["end"] == position(titled)
    issue = next(e for e in diags["bad"][target.as_uri()] if e["code"] == "P002")
    assert issue["range"] == {"start": position(bad[:-1]), "end": position(bad)}, issue


# spec: clients/authors-can-edit-specs-and-follow-references-in-their-editor/editor-registration [cli]
editor = Path("editors/vscode")
package = json.loads((editor / "package.json").read_text())
assert "onLanguage:probata" in package["activationEvents"]
assert (editor / package["main"]).is_file()
assert "vscode-languageclient" in package["dependencies"]
contrib = package["contributes"]
language = next(x for x in contrib["languages"] if x["id"] == "probata")
assert ".probata" in language["extensions"]
options = contrib["configuration"]["properties"]
assert options["probata.path"]["default"] == ""
assert options["probata.roots"]["default"] == [] and options["probata.roots"]["items"]["type"] == "string"
defaults = contrib["configurationDefaults"]["[probata]"]
assert defaults["editor.tabSize"] == 2 and defaults["editor.insertSpaces"] and defaults["editor.formatOnSave"]
config = json.loads((editor / language["configuration"]).read_text())
assert config["comments"]["lineComment"] == "#"
assert all(pair in config["brackets"] for pair in [["{", "}"], ["[", "]"]])
entry = next(g for g in contrib["grammars"] if g["language"] == "probata")
grammar = json.loads((editor / entry["path"]).read_text())
assert entry["scopeName"] == grammar["scopeName"] == "source.probata"
assert all(item["include"][1:] in grammar["repository"] for item in grammar["patterns"])
assert re.match(grammar["repository"]["comment"]["match"], "# Title")
assert re.fullmatch(config["wordPattern"], "payments/charge-card")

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

# spec: clients/authors-can-edit-specs-and-follow-references-in-their-editor/highlight-method-rules [cli]
patterns = grammar["repository"]["method"]["patterns"]
for token in ["method cli", "runner screenshots", "adr use-shots", 'rule "Show help"', "when:", "then:", "rests on:", "body:"]:
    assert any("match" in x and re.fullmatch(x["match"], token) for x in patterns), token
verify = next(x for x in patterns if "begin" in x)
assert re.fullmatch(verify["begin"], "verify: [") and re.fullmatch(verify["end"], "]")
assert any("match" in x and re.fullmatch(x["match"], "ios-snapshot") for x in verify["patterns"])
assert grammar["repository"]["raw"]["begin"] == grammar["repository"]["raw"]["end"] == '"""'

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
    subprocess.run(engine, input=code, text=True, timeout=15, check=True)

# spec: clients/a-second-agent-can-challenge-the-evidence-before-accepting-a-rule/validation-skill-interface [cli]
skill = Path("skills/probata-validation/SKILL.md").read_text()
_, header, body = skill.split("---\n", 2)
assert re.search(r"^name: probata-validation$", header, re.M)
assert re.search(r"^description: .+", header, re.M)
for kind in ["untested", "unrun", "test", "manual", "adequate", "composition"]:
    assert re.search(r"^\| `" + kind + r"` \| .+", body, re.M), kind
assert body.index("probata validate") < body.index("probata validate --all") < body.index("probata judge") < body.rindex("probata validate")
assert "probata verify" not in body
commands = [s for s in body.replace("\\\n", "").splitlines() if s.startswith("probata judge")]
for kind in ["adequate", "composition"]:
    cmd, = [c for c in commands if "--kind " + kind in c]
    assert "--reasoning" in cmd and "--nearest-wrong" in cmd and "met|unmet" in cmd
PY
