//! The extension protocol, `probata.extension/1` (docs/extension-protocol.md): an extension is
//! an executable; Probata sends one JSON request on its stdin and reads one JSON response from
//! its stdout. Three requests: `describe` (the rule types it offers), `check` (whether the
//! evidence that cites a rule covers what the rule claims, property by property) and `run` (run
//! that evidence). Every answer is checked before it is believed: an extension that answers for
//! a rule or a property it was not asked about is rejected.

use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::diag::{Diagnostic, Pos};
use crate::model::{ExtDecl, Model, Rule};
use crate::typed::{self, PType, PValue, PropSchema, TypeSchema};

pub const PROTOCOL: &str = "probata.extension/1";
/// The largest response Probata reads.
pub const MAX_RESPONSE: usize = 4 << 20;
/// The largest evidence file whose content Probata sends; a larger one goes with `content: null`.
pub const MAX_EVIDENCE: usize = 1 << 20;
/// How long `describe` and `check` may take.
pub const QUICK: Duration = Duration::from_secs(30);
/// How long `run` may take unless the extension's `timeout` setting says otherwise.
pub const RUN: Duration = Duration::from_secs(3600);

/// Calls an extension: one request on stdin, one response on stdout, within `timeout`.
pub fn call(exe: &Path, root: &Path, request: &Value, timeout: Duration) -> Result<Value, String> {
    let mut child = Command::new(exe)
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()
        .map_err(|e| format!("cannot start {}: {e}", exe.display()))?;
    let body = request.to_string();
    let mut stdin = child.stdin.take().unwrap();
    // The extension may answer without reading everything: a closed pipe is not an error.
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(body.as_bytes());
    });
    let mut stdout = child.stdout.take().unwrap();
    let reader = std::thread::spawn(move || {
        let mut buf = vec![];
        let _ = (&mut stdout).take(MAX_RESPONSE as u64 + 1).read_to_end(&mut buf);
        // Drain the rest so the extension never blocks on a full pipe.
        let _ = std::io::copy(&mut stdout, &mut std::io::sink());
        buf
    });
    let mut stderr = child.stderr.take().unwrap();
    let errors = std::thread::spawn(move || {
        let mut buf = vec![];
        let _ = stderr.read_to_end(&mut buf);
        buf
    });
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) if started.elapsed() > timeout => {
                let _ = Command::new("kill").args(["-KILL", &format!("-{}", child.id())]).status();
                let _ = child.wait();
                return Err(format!("no answer within {}s: killed", timeout.as_secs()));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => return Err(e.to_string()),
        }
    };
    let _ = writer.join();
    let out = reader.join().unwrap_or_default();
    let err = errors.join().unwrap_or_default();
    if out.len() > MAX_RESPONSE {
        return Err(format!("its response is larger than {} MiB", MAX_RESPONSE >> 20));
    }
    let tail = || {
        let e = String::from_utf8_lossy(&err);
        let lines: Vec<&str> = e.lines().collect();
        lines[lines.len().saturating_sub(5)..].join("\n")
    };
    let parsed: Result<Value, _> = serde_json::from_slice(&out);
    if !status.success() {
        let why = parsed.ok().and_then(|v| v.get("error").and_then(Value::as_str).map(str::to_string)).unwrap_or_else(tail);
        return Err(format!("failed ({status}): {why}"));
    }
    let v = parsed.map_err(|e| format!("its response is not JSON ({e})"))?;
    if let Some(e) = v.get("error") {
        return Err(format!("failed: {}", e.as_str().unwrap_or(&e.to_string())));
    }
    let expected = request.get("protocol").and_then(Value::as_str).unwrap_or(PROTOCOL);
    match v.get("protocol").and_then(Value::as_str) {
        Some(p) if p == expected => Ok(v),
        Some(p) => Err(format!("it speaks `{p}`, not `{expected}`")),
        None => Err(format!("its response has no `protocol` (`{expected}`)")),
    }
}

/// The settings sent as `config`: all but `timeout`, `adequate` and `param <name>`, which
/// Probata reads.
pub fn config(d: &ExtDecl) -> Value {
    let kept: Vec<typed::Prop> = d.settings.iter().filter(|p| p.name != "timeout" && p.name != "adequate" && !p.name.starts_with("param ")).cloned().collect();
    typed::props_json(&kept)
}

/// Whether a passing run of a rule of this type needs an adequate judgement of what `check`
/// leaves undecided: the type's policy (`describe`), unless the project's declaration of the
/// extension says `adequate: required`.
pub fn adequate_required(d: &ExtDecl, schema: &TypeSchema) -> bool {
    schema.adequate_required || d.settings.iter().any(|p| p.name == "adequate" && matches!(&p.value, PValue::Name(w) | PValue::Text(w) if w == "required"))
}

pub fn exe(d: &ExtDecl, root: &Path) -> PathBuf {
    let p = root.join(&d.path);
    std::fs::canonicalize(&p).unwrap_or(p)
}

fn request(d: &ExtDecl, kind: &str) -> Value {
    json!({ "protocol": PROTOCOL, "request": kind, "config": config(d) })
}

/// Asks an extension for its types and checks what it says.
pub fn describe(d: &ExtDecl, root: &Path) -> Result<Vec<TypeSchema>, String> {
    let exe = exe(d, root);
    let mtime = std::fs::metadata(&exe).and_then(|m| m.modified()).map(|t| format!("{t:?}")).unwrap_or_default();
    let key = format!("{}\0{mtime}\0{}", exe.display(), config(d));
    static CACHE: OnceLock<Mutex<HashMap<String, Result<Vec<TypeSchema>, String>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(hit) = cache.lock().unwrap().get(&key) {
        return hit.clone();
    }
    let got = call(&exe, root, &request(d, "describe"), QUICK).and_then(|v| schemas(&d.name, &v));
    cache.lock().unwrap().insert(key, got.clone());
    got
}

/// The `types` of a `describe` response.
pub fn schemas(ext: &str, v: &Value) -> Result<Vec<TypeSchema>, String> {
    let types = v.get("types").and_then(Value::as_array).ok_or("its `describe` response has no `types` list")?;
    let mut out = vec![];
    for t in types {
        let name = t.get("name").and_then(Value::as_str).ok_or("a type has no `name`")?;
        if !crate::model::is_kebab(name) {
            return Err(format!("type `{name}` is not kebab-case"));
        }
        let mut properties: Vec<PropSchema> = vec![];
        for p in t.get("properties").and_then(Value::as_array).ok_or_else(|| format!("type `{name}` has no `properties` list"))? {
            let pname = p.get("name").and_then(Value::as_str).filter(|n| !n.is_empty()).ok_or_else(|| format!("a property of `{name}` has no `name`"))?;
            let ty = p.get("type").and_then(Value::as_str).ok_or_else(|| format!("property `{pname}` of `{name}` has no `type`"))?;
            let ty = PType::parse(ty).map_err(|e| format!("property `{pname}` of `{name}`: {e}"))?;
            if properties.iter().any(|x| x.name == pname) {
                return Err(format!("property `{pname}` of `{name}` is described twice"));
            }
            properties.push(PropSchema {
                name: pname.to_string(),
                ty,
                required: p.get("required").and_then(Value::as_bool).unwrap_or(false),
                says: p.get("says").and_then(Value::as_str).unwrap_or_default().to_string(),
            });
        }
        let evidence = match t.pointer("/evidence/globs") {
            None => vec![],
            Some(g) => g
                .as_array()
                .and_then(|a| a.iter().map(|x| x.as_str().map(str::to_string)).collect::<Option<Vec<_>>>())
                .ok_or_else(|| format!("`evidence.globs` of `{name}` is not a list of texts"))?,
        };
        let adequate_required = match t.get("adequate") {
            None => true,
            Some(v) => match v.as_str() {
                Some("required") => true,
                Some("optional") => false,
                _ => return Err(format!("`adequate` of `{name}` is \"required\" or \"optional\", not {v}")),
            },
        };
        out.push(TypeSchema {
            name: name.to_string(),
            says: t.get("says").and_then(Value::as_str).unwrap_or_default().to_string(),
            properties,
            evidence,
            extension: Some(ext.to_string()),
            adequate_required,
        });
    }
    Ok(out)
}

/// Fills `model.types` with the built-in types and those of every declared extension, then
/// type-checks every typed rule. `root` is where extension paths start.
pub fn resolve(model: &mut Model, root: &Path) -> Vec<Diagnostic> {
    let mut out = crate::methods::package::load(model,root);
    let mut types: BTreeMap<String, TypeSchema> = typed::builtins().into_iter().map(|t| (t.name.clone(), t)).collect();
    for d in &model.ext_decls {
        let at = |code: &'static str, msg: String| {
            let mut x = Diagnostic::error(Pos { line: d.loc.line, col: 1 }, code, msg);
            x.file = d.loc.file.clone();
            x
        };
        match describe(d, root) {
            Err(e) => out.push(at("P118", format!("extension `{}` ({}) cannot describe its types: {e}", d.name, d.path))),
            Ok(ts) => {
                for t in ts {
                    if let Some(prev) = types.get(&t.name) {
                        let by = prev.extension.as_deref().map(|e| format!("extension `{e}`")).unwrap_or_else(|| "Probata (built in)".into());
                        out.push(at("P117", format!("extension `{}` offers type `{}`, which {by} already offers", d.name, t.name)));
                        continue;
                    }
                    types.insert(t.name.clone(), t);
                }
            }
        }
    }
    model.types = types;
    out.extend(typed::check(model));
    out
}

// ---------- check and run ----------

/// What a rule looks like to an extension.
pub fn rule_json(reference: &str, r: &Rule) -> Value {
    json!({ "id": reference, "title": r.title, "type": r.ty, "properties": typed::props_json(&r.props) })
}

fn evidence_json(root: &Path, files: &[String]) -> Value {
    Value::Array(
        files
            .iter()
            .map(|f| {
                let content = std::fs::read(root.join(f)).ok().filter(|b| b.len() <= MAX_EVIDENCE).map(|b| String::from_utf8_lossy(&b).into_owned());
                json!({ "path": f, "content": content })
            })
            .collect(),
    )
}

#[derive(Debug, Clone)]
pub struct Finding {
    pub property: String,
    pub covered: bool,
    pub detail: String,
}

#[derive(Debug, Clone)]
pub struct CheckResult {
    pub findings: Vec<Finding>,
    /// The versioned files the answer rests on.
    pub inputs: Vec<String>,
}

/// What a finding may name: a property the rule has.
fn claimable(r: &Rule) -> Vec<String> {
    r.props.iter().map(|p| p.name.clone()).collect()
}

/// The properties no finding decides: what is left to an adequate judgement.
pub fn undecided(r: &Rule, c: &CheckResult) -> Vec<String> {
    claimable(r).into_iter().filter(|p| !c.findings.iter().any(|f| &f.property == p)).collect()
}

fn answered_for(v: &Value, reference: &str, ext: &str) -> Result<(), String> {
    match v.get("rule").and_then(Value::as_str) {
        Some(r) if r == reference => Ok(()),
        Some(r) => Err(format!("extension `{ext}` answered for `{r}` when asked about `{reference}`: rejected (an extension answers only for the rule it is asked about)")),
        None => Err(format!("extension `{ext}` answered without naming the rule (`rule`)")),
    }
}

fn inputs(v: &Value, files: &[String], ext: &str) -> Result<Vec<String>, String> {
    let list = v.get("inputs").and_then(Value::as_array).ok_or_else(|| format!("extension `{ext}` answered without `inputs`"))?;
    let mut out = vec![];
    for i in list {
        let p = i.as_str().ok_or_else(|| format!("extension `{ext}`: `inputs` holds something that is not a path"))?;
        if !files.iter().any(|f| f == p) {
            return Err(format!("extension `{ext}` says its answer rests on `{p}`, which is not a versioned file under the root: rejected"));
        }
        if !out.iter().any(|x| x == p) {
            out.push(p.to_string());
        }
    }
    out.sort();
    Ok(out)
}

/// `check`: whether the evidence covers what the rule claims, property by property.
pub fn check(d: &ExtDecl, root: &Path, reference: &str, r: &Rule, evidence: &[String], files: &[String]) -> Result<CheckResult, String> {
    let mut req = request(d, "check");
    req["rule"] = rule_json(reference, r);
    req["evidence"] = evidence_json(root, evidence);
    let v = call(&exe(d, root), root, &req, QUICK).map_err(|e| format!("extension `{}` (check {reference}): {e}", d.name))?;
    answered_for(&v, reference, &d.name)?;
    let allowed = claimable(r);
    let mut findings = vec![];
    for f in v.get("findings").and_then(Value::as_array).ok_or_else(|| format!("extension `{}` answered without `findings`", d.name))? {
        let property = f.get("property").and_then(Value::as_str).ok_or_else(|| format!("extension `{}`: a finding has no `property`", d.name))?;
        let covered = f.get("covered").and_then(Value::as_bool).ok_or_else(|| format!("extension `{}`: finding `{property}` has no `covered` (true or false)", d.name))?;
        if !allowed.iter().any(|a| a == property) {
            return Err(format!(
                "extension `{}` reports on `{property}`, which `{reference}` does not claim (it claims {}): rejected",
                d.name,
                allowed.join(", ")
            ));
        }
        findings.push(Finding { property: property.to_string(), covered, detail: f.get("detail").and_then(Value::as_str).unwrap_or_default().to_string() });
    }
    Ok(CheckResult { findings, inputs: inputs(&v, files, &d.name)? })
}

#[derive(Debug, Clone)]
pub struct RunResult {
    pub passed: bool,
    pub detail: String,
    pub inputs: Vec<String>,
}

/// `run`: runs the evidence of a rule. `params` are the values of the `param <name>` settings.
pub fn run(d: &ExtDecl, root: &Path, reference: &str, r: &Rule, evidence: &[String], files: &[String], params: &Value) -> Result<RunResult, String> {
    let mut req = request(d, "run");
    req["rule"] = rule_json(reference, r);
    req["evidence"] = evidence_json(root, evidence);
    req["params"] = params.clone();
    let timeout = d
        .settings
        .iter()
        .find(|p| p.name == "timeout")
        .and_then(|p| match &p.value {
            PValue::Name(w) | PValue::Text(w) => crate::model::duration_secs(w),
            _ => None,
        })
        .map(Duration::from_secs)
        .unwrap_or(RUN);
    let v = call(&exe(d, root), root, &req, timeout).map_err(|e| format!("extension `{}` (run {reference}): {e}", d.name))?;
    answered_for(&v, reference, &d.name)?;
    let passed = v.get("passed").and_then(Value::as_bool).ok_or_else(|| format!("extension `{}` answered without `passed` (true or false)", d.name))?;
    Ok(RunResult { passed, detail: v.get("detail").and_then(Value::as_str).unwrap_or_default().to_string(), inputs: inputs(&v, files, &d.name)? })
}

/// The `param <name>: ["program", "arg"…]` settings, each run from the root: name → its output.
pub fn params(d: &ExtDecl, root: &Path) -> Result<Value, String> {
    let mut out = serde_json::Map::new();
    for p in d.settings.iter().filter(|p| p.name.starts_with("param ")) {
        let name = p.name["param ".len()..].trim();
        let argv: Vec<String> = match &p.value {
            PValue::List(v) => v.iter().filter_map(|x| if let PValue::Text(t) = x { Some(t.clone()) } else { None }).collect(),
            PValue::Text(t) => vec![t.clone()],
            _ => vec![],
        };
        if argv.is_empty() {
            return Err(format!("extension `{}`: `param {name}` is the command whose output is the value, like [\"scripts/udid.sh\"]", d.name));
        }
        let o = Command::new(&argv[0]).args(&argv[1..]).current_dir(root).stdin(Stdio::null()).stderr(Stdio::null()).output();
        match o {
            Ok(o) if o.status.success() => {
                out.insert(name.to_string(), json!(String::from_utf8_lossy(&o.stdout).trim()));
            }
            Ok(o) => return Err(format!("param {name}: `{}` failed ({})", argv.join(" "), o.status)),
            Err(e) => return Err(format!("param {name}: cannot run `{}`: {e}", argv[0])),
        }
    }
    Ok(Value::Object(out))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// An extension in a fresh folder that prints `answer` and exits with `code`.
    pub fn fake(name: &str, answer: &str, code: i32) -> (PathBuf, ExtDecl) {
        let base = std::env::var("TEST_TMPDIR").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
        let root = base.join(format!("probata-ext-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let script = format!("#!/bin/sh\ncat > /dev/null\ncat <<'EOF'\n{answer}\nEOF\nexit {code}\n");
        let path = root.join("ext");
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let decl = ExtDecl { name: name.into(), path: "ext".into(), settings: vec![], loc: crate::model::Loc { file: "x.probata".into(), line: 1 } };
        (root, decl)
    }

    fn rule(src: &str) -> Rule {
        let mut model = Model::default();
        let mut b = crate::model::Builder::new(&mut model, "x.probata");
        b.file(&crate::syntax::parse(src));
        assert!(b.diags.is_empty(), "{:?}", b.diags);
        model.components.into_values().next().unwrap().rules.into_iter().next().unwrap()
    }

    const RULE: &str = "component x;\n\nrule \"Opens\": e2e {\n  open: \"app://x\"\n  expect: [\"A\"]\n}\n";

    #[test]
    fn describe_reads_the_types() {
        let (root, d) = fake("describe", r#"{"protocol":"probata.extension/1","types":[{"name":"e2e","says":"A flow.","properties":[{"name":"open","type":"Text","required":true},{"name":"back to","type":"Text"}],"evidence":{"globs":["**/*.yaml"]}}]}"#, 0);
        let ts = describe(&d, &root).unwrap();
        assert_eq!(ts[0].name, "e2e");
        assert_eq!(ts[0].properties[1].name, "back to");
        assert_eq!(ts[0].evidence, ["**/*.yaml"]);
        assert!(ts[0].adequate_required, "without `adequate`, a judgement is required");
        let (root, d) = fake("describe-optional", r#"{"protocol":"probata.extension/1","types":[{"name":"unit","properties":[],"adequate":"optional"}]}"#, 0);
        let ts = describe(&d, &root).unwrap();
        assert!(!ts[0].adequate_required);
        assert!(!adequate_required(&d, &ts[0]));
        // The project may require it; Probata reads that setting and never sends it.
        let mut d = d;
        d.settings.push(typed::Prop { name: "adequate".into(), value: PValue::Name("required".into()), line: 2 });
        assert!(adequate_required(&d, &ts[0]));
        assert_eq!(config(&d), json!({}));
    }

    #[test]
    fn bad_answers_are_refused() {
        let cases = [
            ("notjson", "this is not json", 0, "not JSON"),
            ("noproto", r#"{"types":[]}"#, 0, "no `protocol`"),
            ("oldproto", r#"{"protocol":"probata.extension/0","types":[]}"#, 0, "speaks `probata.extension/0`"),
            ("failed", r#"{"error":"no mav on PATH"}"#, 3, "no mav on PATH"),
            ("badtype", r#"{"protocol":"probata.extension/1","types":[{"name":"t","properties":[{"name":"p","type":"Float"}]}]}"#, 0, "`Float` is not a property type"),
            ("openexample", r#"{"protocol":"probata.extension/1","types":[{"name":"t","properties":[{"name":"example","type":"example{}"}]}]}"#, 0, "property `example` of `t`: `example{}` is not a property type"),
            ("badpolicy", r#"{"protocol":"probata.extension/1","types":[{"name":"t","properties":[],"adequate":"never"}]}"#, 0, "`adequate` of `t` is \"required\" or \"optional\""),
        ];
        for (name, answer, code, want) in cases {
            let (root, d) = fake(name, answer, code);
            let e = describe(&d, &root).unwrap_err();
            assert!(e.contains(want), "{name}: {e}");
        }
    }

    #[test]
    fn an_answer_for_another_rule_or_property_is_rejected() {
        let r = rule(RULE);
        let files = vec!["flows/a.yaml".to_string()];
        let (root, d) = fake("other-rule", r#"{"protocol":"probata.extension/1","rule":"x/another","findings":[],"inputs":[]}"#, 0);
        let e = check(&d, &root, "x/opens", &r, &[], &files).unwrap_err();
        assert!(e.contains("answered for `x/another` when asked about `x/opens`"), "{e}");
        let (root, d) = fake("other-prop", r#"{"protocol":"probata.extension/1","rule":"x/opens","findings":[{"property":"session","covered":true}],"inputs":[]}"#, 0);
        let e = check(&d, &root, "x/opens", &r, &[], &files).unwrap_err();
        assert!(e.contains("reports on `session`, which `x/opens` does not claim"), "{e}");
        let (root, d) = fake("other-input", r#"{"protocol":"probata.extension/1","rule":"x/opens","findings":[],"inputs":["/etc/passwd"]}"#, 0);
        let e = check(&d, &root, "x/opens", &r, &[], &files).unwrap_err();
        assert!(e.contains("not a versioned file"), "{e}");
        let (root, d) = fake("good", r#"{"protocol":"probata.extension/1","rule":"x/opens","findings":[{"property":"open","covered":true,"detail":"ok"}],"inputs":["flows/a.yaml"]}"#, 0);
        let c = check(&d, &root, "x/opens", &r, &[], &files).unwrap();
        assert_eq!(c.inputs, files);
        assert_eq!(undecided(&r, &c), ["expect"]);
    }

    #[test]
    fn a_slow_extension_is_killed() {
        let base = std::env::var("TEST_TMPDIR").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
        let root = base.join(format!("probata-ext-slow-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("ext"), "#!/bin/sh\nsleep 5\n").unwrap();
        std::fs::set_permissions(root.join("ext"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let e = call(&root.join("ext"), &root, &json!({}), Duration::from_millis(300)).unwrap_err();
        assert!(e.contains("killed"), "{e}");
    }
}
