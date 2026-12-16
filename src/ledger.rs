// implements: ledger
//! The ledger: what verified each check and judged each unit, as fingerprints only (no dates, no
//! names, no free text), in small files committed with the code:
//!
//!   .probata/ledger/<component>/methods/<unit>/<method>.json  {"format":1,"entries":[{fingerprint, verdict, evidence}]}
//!   .probata/ledger/<component>/composition/<rule>.json       the review of a parent by its children
//!
//! An adequate review is made on demand and never recorded: `retire_adequate` removes the
//! `adequate/` folders that earlier versions wrote.
//!
//! A unit is a rule's id, or `Machine/event`.
//!
//! Each file keeps the last `KEEP` fingerprints, newest first, so branches that verify in parallel
//! add to each other instead of overwriting. `probata merge-ledger` joins two versions for git:
//! newest of each side in turn, duplicates once, and on the same fingerprint `unmet` wins over `incomplete`, which wins over `met`.

use std::path::Path;
use std::process::Command;

use serde::{Deserialize, Serialize};

pub const KEEP: usize = 8;
pub const FORMAT: u32 = 1;
pub const ATTRIBUTE: &str = ".probata/ledger/** merge=probata-ledger";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Judgement {
    pub fingerprint: String,
    /// met, unmet or, for a method check that was cut short, incomplete.
    pub verdict: String,
    /// A method check: `blake3:<hash>` of each artifact its runner reported. A capture or video
    /// judgment: `<path> <digest>` of each evidence file. Empty for other judgements.
    #[serde(default)]
    pub evidence: Vec<String>,
    /// What went into the fingerprint, kept on the newest entry only: `validate --why` compares it
    /// with what goes in now.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<Input>,
}

/// One thing a fingerprint rests on: its role (`meaning`, `test`, `implementation`, `contract`…), what it
/// is (a path, a reference or a name) and its digest. No content.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub role: String,
    pub id: String,
    pub digest: String,
}

/// The canonical inputs of a fingerprint, each role and id once: the fingerprint is their digest,
/// so what is stored explains exactly what was fingerprinted.
#[derive(Debug, Clone, Default)]
pub struct Inputs(std::collections::BTreeMap<(String, String), String>);

/// Every role an input of a recorded fingerprint can have: the conformance corpus holds a case of each.
pub const ROLES: &[&str] = &[
    "meaning", "method", "test", "implementation", "runner-input", "runner", "package", "selector", "boundary", "contract",
    "criteria", "evidence", "code", "parent", "child",
];

/// The roles only an on-demand adequate review has: it is printed, never recorded.
pub const REVIEW_ROLES: &[&str] = &["selection", "selection-file"];

impl Inputs {
    pub fn add(&mut self, role: &str, id: impl Into<String>, digest: impl Into<String>) {
        debug_assert!(ROLES.contains(&role) || REVIEW_ROLES.contains(&role), "`{role}` is not in ledger::ROLES: add it, and a case of it to the corpus");
        self.0.insert((role.into(), id.into()), digest.into());
    }

    pub fn list(&self) -> Vec<Input> {
        self.0.iter().map(|((role, id), digest)| Input { role: role.clone(), id: id.clone(), digest: digest.clone() }).collect()
    }

    /// The digest of the list. A rule's children count by their meaning, not their references, so
    /// renaming one keeps its parent's fingerprint.
    pub fn fingerprint(&self) -> String {
        let mut canonical: Vec<(&str, &str, &str)> = self.0.iter()
            .map(|((role, id), digest)| (role.as_str(), if role == "child" { "" } else { id.as_str() }, digest.as_str()))
            .collect();
        canonical.sort();
        crate::methods::digest(serde_json::json!(canonical))
    }
}

/// What changed between the inputs stored with the newest entry and the current ones, as
/// `added|removed|changed <role> <id>`, in role and id order.
pub fn changes(stored: &[Input], now: &[Input]) -> Vec<String> {
    use std::collections::BTreeMap;
    let index = |l: &[Input]| l.iter().map(|i| ((i.role.clone(), i.id.clone()), i.digest.clone())).collect::<BTreeMap<_, _>>();
    let (before, after) = (index(stored), index(now));
    let mut keys: Vec<_> = before.keys().chain(after.keys()).cloned().collect();
    keys.sort();
    keys.dedup();
    keys.into_iter().filter_map(|k| {
        let what = match (before.get(&k), after.get(&k)) {
            (None, Some(_)) => "added",
            (Some(_), None) => "removed",
            (Some(a), Some(b)) if a != b => "changed",
            _ => return None,
        };
        Some(format!("{what} {} {}", k.0, k.1))
    }).collect()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct JudgedEntry {
    pub format: u32,
    pub entries: Vec<Judgement>,
}

/// Removes the `adequate/` folder of every component of the ledger under `root`, which earlier
/// versions wrote, and returns each one removed, relative to `root`, in order.
pub fn retire_adequate(root: &Path) -> Result<Vec<String>, String> {
    let ledger = root.join(".probata/ledger");
    let components = match std::fs::read_dir(&ledger) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(format!("{}: {e}", ledger.display())),
        Ok(entries) => entries,
    };
    let mut retired = vec![];
    for entry in components {
        let folder = entry.map_err(|e| e.to_string())?.path().join("adequate");
        if folder.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            std::fs::remove_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
            retired.push(folder.strip_prefix(root).unwrap_or(&folder).display().to_string());
        }
    }
    retired.sort();
    Ok(retired)
}

pub fn read<T: for<'a> Deserialize<'a> + Default>(path: &Path) -> Result<T, String> {
    match std::fs::read_to_string(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(format!("{}: {e}", path.display())),
        Ok(s) => serde_json::from_str(&s).map_err(|e| format!("{}: not a ledger entry Probata can read: {e}", path.display())),
    }
}

/// Refuses an entry of another format or with a verdict Probata does not know.
pub fn check(entry: &JudgedEntry) -> Result<(), String> {
    if entry.format != FORMAT {
        return Err(format!("format {} is not {FORMAT}", entry.format));
    }
    match entry.entries.iter().find(|j| !matches!(j.verdict.as_str(), "met" | "unmet" | "incomplete")) {
        Some(j) => Err(format!("`{}` is not a verdict", j.verdict)),
        None => Ok(()),
    }
}

/// A judged entry (composition or judgment), refused when its format or a verdict is not
/// one Probata knows, or when it is `incomplete`, which only a method check can be.
pub fn read_judged(path: &Path) -> Result<JudgedEntry, String> {
    if !path.try_exists().map_err(|e| format!("{}: {e}", path.display()))? {
        return Ok(JudgedEntry { format: FORMAT, entries: vec![] });
    }
    let entry: JudgedEntry = read(path)?;
    check(&entry)
        .and_then(|()| match entry.entries.iter().any(|j| j.verdict == "incomplete") {
            true => Err("`incomplete` is a verdict of a method check only".into()),
            false => Ok(()),
        })
        .map_err(|why| format!("{}: not a ledger entry Probata can read: {why}", path.display()))?;
    Ok(entry)
}

pub fn write<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
    let text = serde_json::to_string_pretty(value).unwrap() + "\n";
    let tmp = path.with_extension(format!("json.{}.tmp", std::process::id()));
    std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, path)).map_err(|e| format!("{}: {e}", path.display()))
}

/// Newest of each side in turn (ours first), each key once, at most KEEP.
fn alternate<T: Clone>(ours: &[T], theirs: &[T], key: impl Fn(&T) -> String) -> Vec<T> {
    let mut out: Vec<T> = vec![];
    let mut seen = std::collections::HashSet::new();
    for i in 0..ours.len().max(theirs.len()) {
        for side in [ours, theirs] {
            if let Some(x) = side.get(i) {
                if seen.insert(key(x)) {
                    out.push(x.clone());
                }
            }
        }
    }
    out.truncate(KEEP);
    out
}

pub fn join_judged(ours: &JudgedEntry, theirs: &JudgedEntry) -> JudgedEntry {
    let mut entries = alternate(&ours.entries, &theirs.entries, |j| j.fingerprint.clone());
    // The same fingerprint judged both ways: unmet wins, and the evidence of both is kept.
    for e in &mut entries {
        for other in ours.entries.iter().chain(&theirs.entries).filter(|o| o.fingerprint == e.fingerprint) {
            if other.verdict == "unmet" || (other.verdict == "incomplete" && e.verdict == "met") {
                e.verdict.clone_from(&other.verdict);
            }
            for ev in &other.evidence {
                if !e.evidence.contains(ev) {
                    e.evidence.push(ev.clone());
                }
            }
        }
    }
    entries.iter_mut().skip(1).for_each(|e| e.inputs.clear());
    if let Some(first) = entries.first_mut().filter(|e| e.inputs.is_empty()) {
        first.inputs = ours.entries.iter().chain(&theirs.entries).find(|o| o.fingerprint == first.fingerprint && !o.inputs.is_empty()).map(|o| o.inputs.clone()).unwrap_or_default();
    }
    JudgedEntry { format: FORMAT, entries }
}

pub fn add_judgement(entry: &mut JudgedEntry, j: Judgement) {
    entry.format = FORMAT;
    entry.entries.retain(|e| e.fingerprint != j.fingerprint);
    for older in &mut entry.entries {
        older.inputs.clear();
    }
    entry.entries.insert(0, j);
    entry.entries.truncate(KEEP);
}

/// git merge driver: `probata merge-ledger %O %A %B %P`. Writes the join into %A.
/// The base (%O) is not needed: the join of two histories does not depend on it.
pub fn merge_driver(args: &[String]) -> Result<(), String> {
    let [_base, ours, theirs, ..] = args else {
        return Err("usage: probata merge-ledger <base> <ours> <theirs> [path]".into());
    };
    let (ours, theirs) = (Path::new(ours), Path::new(theirs));
    let text_o = std::fs::read_to_string(ours).map_err(|e| e.to_string())?;
    let text_t = std::fs::read_to_string(theirs).map_err(|e| e.to_string())?;
    // On an error ours is left untouched: git reports the conflict.
    let joined = join_texts(&text_o, &text_t)?;
    std::fs::write(ours, joined).map_err(|e| e.to_string())
}

/// The join of two texts of one ledger file, ending in a newline.
pub fn join_texts(ours: &str, theirs: &str) -> Result<String, String> {
    let parse = |text: &str| serde_json::from_str::<JudgedEntry>(text).ok().filter(|e| check(e).is_ok());
    match (parse(ours), parse(theirs)) {
        (Some(a), Some(b)) => Ok(serde_json::to_string_pretty(&join_judged(&a, &b)).unwrap() + "\n"),
        _ => Err("invalid_ledger: one side is not a ledger entry Probata can read".into()),
    }
}

/// Registers the merge driver in this repository's git config and makes sure .gitattributes
/// routes the ledger to it. Refuses a program that does not answer as Probata.
pub fn register(root: &Path, program: &str) -> Result<String, String> {
    let ok = Command::new(program).arg("--version").output().map(|o| String::from_utf8_lossy(&o.stdout).starts_with("probata ")).unwrap_or(false);
    if !ok {
        return Err(format!("`{program}` does not answer as probata: give the path of the probata binary"));
    }
    let set = |key: &str, value: &str| {
        Command::new("git").arg("-C").arg(root).args(["config", key, value]).status().map(|s| s.success()).unwrap_or(false)
    };
    if !set("merge.probata-ledger.name", "Probata ledger join") || !set("merge.probata-ledger.driver", &format!("{program} merge-ledger %O %A %B %P")) {
        return Err(format!("{} is not a git repository", root.display()));
    }
    let attrs = root.join(".gitattributes");
    let current = std::fs::read_to_string(&attrs).unwrap_or_default();
    if !current.lines().any(|l| l.trim() == ATTRIBUTE) {
        let sep = if current.is_empty() || current.ends_with('\n') { "" } else { "\n" };
        std::fs::write(&attrs, format!("{current}{sep}{ATTRIBUTE}\n")).map_err(|e| e.to_string())?;
        return Ok(format!("registered `{program}` and added `{ATTRIBUTE}` to .gitattributes (commit it)"));
    }
    Ok(format!("registered `{program}`; .gitattributes already routes the ledger"))
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: ledger/every-program-that-links-probata-reads-the-same-ledger [unit]
    #[test]
    fn the_published_recipe_gives_the_fingerprints_probata_computes() {
        let page = std::fs::read_to_string("docs/contracts/runtime.md").unwrap();
        let block = |name: &str| page.split_once(&format!("```{name}\n")).unwrap().1.split_once("\n```").unwrap().0.to_string();
        let files: std::collections::BTreeMap<String, String> = serde_json::from_str(&block("project")).unwrap();
        let corpus: Vec<serde_json::Value> = serde_json::from_str(&std::fs::read_to_string("docs/contracts/conformance/projects.json").unwrap()).unwrap();
        let shop = corpus.iter().find(|c| c["name"] == "shop").expect("the corpus holds the worked example");
        assert_eq!(serde_json::to_value(&files).unwrap(), shop["project"], "the worked example is the corpus project `shop`");
        let files: Vec<_> = files.iter().map(|(path, text)| (path.as_str(), text.as_str())).collect();
        let root = crate::verify::tests::repo("published-recipe", &files);
        let ws = crate::load(&[root.join("specs")], &root);
        let cx = crate::verify::context(&ws.model, &root).unwrap();
        let shop = &ws.model.components["shop"];
        let rule = |reference: &str| crate::verify::find_rule(&ws.model, reference).unwrap();
        let (buy, refund) = (rule("shop/buy"), rule("shop/buy/refund"));
        let evaluate = |r| crate::methods::evaluate(&cx, shop, r).unwrap();
        let (file, passed) = evaluate(buy).fingerprints().map(|(p, fp)| (p.to_path_buf(), fp.to_string())).next().unwrap();
        write(&file, &JudgedEntry { format: FORMAT, entries: vec![Judgement { fingerprint: passed, verdict: "met".into(), evidence: vec![], inputs: vec![] }] }).unwrap();
        let (bought, refunded) = (evaluate(buy), evaluate(refund));
        let composed = crate::reviews::composition(&cx, shop, buy).unwrap();
        let mut computed = vec![
            ("rule shop/buy".to_string(), crate::verify::rule_hash(buy)),
            ("rule shop/buy/refund".into(), crate::verify::rule_hash(refund)),
            ("adr shop/trust".into(), crate::verify::decision_hash(crate::links::find_decision(&ws.model, "shop/trust").unwrap())),
            ("event shop/Order/pay".into(), crate::verify::event_hash(&shop.machines[0], "pay")),
            ("meaning of shop/buy".into(), bought.review_inputs.iter().find(|i| i.role == "meaning").unwrap().digest.clone()),
            ("meaning of shop/buy/refund".into(), refunded.judgments[0].inputs.iter().find(|i| i.role == "meaning").unwrap().digest.clone()),
        ];
        let entries = [
            ("check shop/buy[unit]", bought.fingerprints().next().unwrap().1.to_string(), bought.inputs()[0].to_vec()),
            ("judgment shop/buy/refund[review]", refunded.judgments[0].fingerprint.clone(), refunded.judgments[0].inputs.clone()),
            ("composition shop/buy", composed.fingerprint, composed.inputs),
        ];
        for (name, fingerprint, inputs) in entries {
            let values = inputs.into_iter().filter(|i| matches!(i.role.as_str(), "method" | "selection" | "criteria" | "parent" | "child"));
            computed.extend(values.map(|i| (format!("{name}: {} {}", i.role, i.id), i.digest)));
            computed.push((name.into(), fingerprint));
        }
        let _ = std::fs::remove_dir_all(&root);

        let mut published = vec![];
        for line in block("fingerprints").lines() {
            let (name, rest) = line.split_once(" = ").unwrap();
            let (digest, value) = rest.split_once(' ').unwrap();
            let hashed = crate::canonical::json(&serde_json::from_str(value).unwrap());
            assert_eq!(blake3::hash(hashed.as_bytes()).to_hex()[..digest.len()], *digest, "{name}");
            published.push((name.to_string(), digest.to_string()));
        }
        published.sort();
        computed.sort();
        assert_eq!(published, computed);
    }

    // spec: verification/results-say-what-they-rest-on/entries-keep-their-inputs [unit]
    #[test]
    fn inputs_explain_the_fingerprint_and_only_the_newest_entry_keeps_them() {
        let mut a = Inputs::default();
        a.add("meaning", "rule", "m1");
        a.add("child", "shop/a", "c1");
        a.add("test", "tests/a.rs", "t1");
        let mut renamed = Inputs::default();
        renamed.add("meaning", "rule", "m1");
        renamed.add("child", "shop/b", "c1");
        renamed.add("test", "tests/a.rs", "t1");
        assert_eq!(a.fingerprint(), renamed.fingerprint());
        let mut b = a.clone();
        b.add("test", "tests/a.rs", "t2");
        b.add("implementation", "src/a.rs", "o1");
        assert_ne!(a.fingerprint(), b.fingerprint());
        let mut gone = a.list();
        gone.retain(|i| i.role != "child");
        assert_eq!(changes(&a.list(), &b.list()), ["added implementation src/a.rs", "changed test tests/a.rs"]);
        assert_eq!(changes(&a.list(), &gone), ["removed child shop/a"]);
        let mut entry = JudgedEntry::default();
        for (fp, inputs) in [("f1", a.list()), ("f2", b.list())] {
            add_judgement(&mut entry, Judgement { fingerprint: fp.into(), verdict: "met".into(), evidence: vec![], inputs });
        }
        assert_eq!((entry.entries[0].inputs.len(), entry.entries[1].inputs.len()), (4, 0));
        let text = serde_json::to_string(&entry).unwrap();
        assert!(!text.contains(r#""inputs":[]"#), "{text}");
    }

    fn s(p: &[&str]) -> JudgedEntry {
        JudgedEntry { format: 1, entries: p.iter().map(|x| Judgement { fingerprint: x.to_string(), verdict: "met".into(), evidence: vec![], inputs: vec![] }).collect() }
    }

    fn fps(e: &JudgedEntry) -> Vec<&str> {
        e.entries.iter().map(|j| j.fingerprint.as_str()).collect()
    }

    // spec: ledger/merging-branches-keeps-recent-passes-and-preserves-objections/keep-recent-passes-from-both-branches [unit]
    #[test]
    fn entries_join_alternating_newest_first_and_keep_eight() {
        assert_eq!(fps(&join_judged(&s(&["a2", "a1", "base"]), &s(&["b1", "base"]))), ["a2", "b1", "a1", "base"]);
        let many: Vec<String> = (0..10).map(|i| format!("x{i}")).collect();
        let m: Vec<&str> = many.iter().map(String::as_str).collect();
        assert_eq!(join_judged(&s(&m), &s(&[])).entries.len(), KEEP);
    }

    // spec: ledger/merging-branches-keeps-recent-passes-and-preserves-objections/keep-recent-passes-from-both-branches [unit]
    #[test]
    fn joining_with_itself_changes_nothing() {
        let a = s(&["a", "b"]);
        assert_eq!(join_judged(&a, &a), a);
    }

    // spec: ledger/merging-branches-keeps-recent-passes-and-preserves-objections/a-rejection-survives-a-conflicting-approval [unit]
    #[test]
    fn on_the_same_fingerprint_unmet_wins() {
        let j = |v: &str, e: &str| JudgedEntry { format: 1, entries: vec![Judgement { fingerprint: "f".into(), verdict: v.into(), evidence: vec![e.into()], inputs: vec![] }] };
        let joined = join_judged(&j("met", "blake3:1"), &j("unmet", "blake3:2"));
        assert_eq!(joined.entries.len(), 1);
        assert_eq!(joined.entries[0].verdict, "unmet");
        assert_eq!(joined.entries[0].evidence, ["blake3:1", "blake3:2"]);
        for (weak, strong) in [("met", "incomplete"), ("incomplete", "unmet")] {
            let (a, b) = (j(weak, "a"), j(strong, "b"));
            assert_eq!(join_judged(&a, &b).entries[0].verdict, strong);
            assert_eq!(join_judged(&b, &a).entries[0].verdict, strong);
        }
    }

    // spec: ledger/merging-branches-keeps-recent-passes-and-preserves-objections/refuse-unknown-ledger-fields [unit]
    #[test]
    fn unknown_fields_are_not_a_ledger_entry() {
        assert!(serde_json::from_str::<JudgedEntry>(r#"{"format":1,"entries":[],"note":"x"}"#).is_err());
    }

    // spec: ledger/merging-branches-keeps-recent-passes-and-preserves-objections/refuse-unknown-ledger-fields [unit]
    #[test]
    fn a_merge_refuses_another_format_or_an_unknown_verdict() {
        let entry = |format: u32, verdict: &str| format!(r#"{{"format":{format},"entries":[{{"fingerprint":"f","verdict":"{verdict}","evidence":[]}}]}}"#);
        join_texts(&entry(1, "met"), &entry(1, "unmet")).unwrap();
        for (ours, theirs) in [(entry(2, "met"), entry(1, "met")), (entry(1, "met"), entry(2, "met")), (entry(1, "met"), entry(1, "weird")), (entry(1, "weird"), entry(1, "met"))] {
            assert!(join_texts(&ours, &theirs).unwrap_err().starts_with("invalid_ledger"), "{ours} + {theirs}");
        }
        let base = std::env::var("TEST_TMPDIR").map(std::path::PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
        let dir = base.join(format!("probata-ledger-format-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("review.json");
        std::fs::write(&path, entry(2, "met")).unwrap();
        assert!(read_judged(&path).unwrap_err().ends_with("not a ledger entry Probata can read: format 2 is not 1"));
        std::fs::write(&path, entry(1, "weird")).unwrap();
        assert!(read_judged(&path).unwrap_err().ends_with("`weird` is not a verdict"));
        std::fs::write(&path, entry(1, "incomplete")).unwrap();
        assert!(read_judged(&path).unwrap_err().ends_with("`incomplete` is a verdict of a method check only"));
        std::fs::write(&path, entry(1, "met")).unwrap();
        assert_eq!(read_judged(&path).unwrap().entries.len(), 1);
        assert_eq!(read_judged(&dir.join("none.json")).unwrap(), JudgedEntry { format: FORMAT, entries: vec![] });
        let _ = std::fs::remove_dir_all(&dir);
    }

    // spec: ledger/merging-branches-keeps-recent-passes-and-preserves-objections/refuse-unknown-ledger-fields [unit]
    #[test]
    fn a_merge_reads_the_inputs_of_the_first_entry_from_ours_and_else_from_theirs() {
        let input = |id: &str| Input { role: "implementation".into(), id: id.into(), digest: "d".into() };
        let entry = |fingerprint: &str, inputs: Vec<Input>| JudgedEntry { format: FORMAT, entries: vec![Judgement { fingerprint: fingerprint.into(), verdict: "met".into(), evidence: vec![], inputs }] };
        let both = join_judged(&entry("f", vec![input("ours.rs")]), &entry("f", vec![input("theirs.rs")]));
        assert_eq!(both.entries[0].inputs, vec![input("ours.rs")]);
        let only_theirs = join_judged(&entry("f", vec![]), &entry("f", vec![input("theirs.rs")]));
        assert_eq!(only_theirs.entries[0].inputs, vec![input("theirs.rs")]);
        let other = join_judged(&entry("g", vec![]), &entry("f", vec![input("theirs.rs")]));
        assert!(other.entries.iter().all(|e| e.inputs.is_empty()));
    }

    // spec: ledger/merging-branches-keeps-recent-passes-and-preserves-objections/refuse-unknown-ledger-fields [unit]
    #[test]
    fn a_merge_keeps_the_inputs_of_the_newest_entry_only() {
        let input = |id: &str| Input { role: "implementation".into(), id: id.into(), digest: "d".into() };
        let entry = |fingerprint: &str, id: &str| Judgement { fingerprint: fingerprint.into(), verdict: "met".into(), evidence: vec![], inputs: vec![input(id)] };
        let ours = JudgedEntry { format: FORMAT, entries: vec![entry("a", "a.rs")] };
        let theirs = JudgedEntry { format: FORMAT, entries: vec![entry("b", "b.rs")] };
        let joined = join_judged(&ours, &theirs);
        assert_eq!(joined.entries.iter().map(|e| e.fingerprint.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(joined.entries[0].inputs, vec![input("a.rs")]);
        assert!(joined.entries[1].inputs.is_empty());
    }
}
