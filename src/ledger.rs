// implements: ledger
//! The ledger: what verified each check and judged each unit, as fingerprints only (no dates, no
//! names, no free text), in small files:
//!
//!   <component>/methods/<unit>/<method>.json  {"format":1,"entries":[{fingerprint, verdict, evidence}]}
//!   <component>/composition/<rule>.json       the review of a parent by its children
//!   <component>/conventions/<rule>/<method>/<component>/<rule>.json
//!                                             a convention's check on a rule that follows it
//!
//! In a git project they live in the ref `refs/probata/ledger`, outside every branch, shared with
//! the remote by each command that writes; elsewhere in the folder `.probata/ledger/` (`store`).
//! The code names a file by its address, `<root>/.probata/ledger/<key>`, and every read and write
//! goes through the store of its root.
//!
//! An adequate review is made on demand and never recorded: `retire_adequate` removes the
//! `adequate/` folders that earlier versions wrote.
//!
//! A unit is a rule's id, or `Machine/event`.
//!
//! Each file keeps the last `KEEP` fingerprints, newest first, so branches that verify in parallel
//! add to each other instead of overwriting. Two versions of a file join (`join_texts`) newest of
//! each side in turn, duplicates once, and on the same fingerprint `unmet` wins over `incomplete`,
//! which wins over `met`.

pub mod store;

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Every branch writes the same ledger: enough fingerprints that the passes of many branches do
/// not push out the one of the main branch.
pub const KEEP: usize = 64;
pub const FORMAT: u32 = 1;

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
    /// The model that judged, for a judgment recorded with one. Not part of the fingerprint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The id in `lists` of what the tests of this pass read, for a method whose extension says it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reads: Option<String>,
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
    "criteria", "instructions", "evidence", "code", "parent", "child", "decision", "subject", "read",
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

    /// The digest of the list. A rule's children, and the rule a convention is checked on, count by
    /// their meaning, not their references, so renaming one keeps the fingerprint.
    pub fn fingerprint(&self) -> String {
        let mut canonical: Vec<(&str, &str, &str)> = self.0.iter()
            .map(|((role, id), digest)| (role.as_str(), if role == "child" || role == "subject" { "" } else { id.as_str() }, digest.as_str()))
            .collect();
        canonical.sort();
        // The text `canonical::json` writes of a list of lists of strings.
        crate::methods::digest_of(&serde_json::to_string(&canonical).unwrap())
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
    /// Each list of read files and folders, once, however many entries share it.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub lists: std::collections::BTreeMap<String, Vec<String>>,
}

impl JudgedEntry {
    pub fn read_list(&self, j: &Judgement) -> &[String] {
        j.reads.as_ref().and_then(|id| self.lists.get(id)).map(Vec::as_slice).unwrap_or_default()
    }

    /// Adds a result whose tests read `list`.
    pub fn add_with_reads(&mut self, mut j: Judgement, list: &[String]) {
        if !list.is_empty() {
            let id = crate::methods::digest_of(&serde_json::to_string(list).unwrap());
            self.lists.insert(id.clone(), list.to_vec());
            j.reads = Some(id);
        }
        add_judgement(self, j);
    }

    fn prune(&mut self) {
        let used: std::collections::BTreeSet<&String> = self.entries.iter().filter_map(|j| j.reads.as_ref()).collect();
        self.lists.retain(|id, _| used.contains(id));
    }
}

/// The address of a ledger file of `root`: where the code names it.
pub fn address(root: &Path, key: &str) -> PathBuf {
    root.join(store::FOLDER).join(key)
}

/// The root and the key of an address.
fn locate(path: &Path) -> Result<(PathBuf, String), String> {
    let parts: Vec<_> = path.components().collect();
    let at = parts.windows(2).rposition(|w| w[0].as_os_str() == ".probata" && w[1].as_os_str() == "ledger")
        .ok_or_else(|| format!("{} is not a ledger file", path.display()))?;
    let root: PathBuf = parts[..at].iter().collect();
    let root = if root.as_os_str().is_empty() { PathBuf::from(".") } else { root };
    let key = parts[at + 2..].iter().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
    Ok((root, key))
}

/// Whether `files`, a ledger by key, holds a result of the ledger file `path` at `fingerprint`.
pub(crate) fn holds(files: &std::collections::BTreeMap<String, String>, path: &Path, fingerprint: &str) -> bool {
    locate(path).ok()
        .and_then(|(_, key)| serde_json::from_str::<JudgedEntry>(files.get(&key)?).ok())
        .is_some_and(|entry| entry.entries.iter().any(|j| j.fingerprint == fingerprint))
}

/// The text of a ledger file, `None` when there is none.
pub fn read_text(path: &Path) -> Result<Option<String>, String> {
    read_text_in(&*store::open(&locate(path)?.0)?, path)
}

/// `read_text` from a ledger already open.
pub(crate) fn read_text_in(store: &store::Store, path: &Path) -> Result<Option<String>, String> {
    store.read(&locate(path)?.1)
}

/// Writes a ledger entry to its store.
pub fn write_entry(path: &Path, entry: &JudgedEntry) -> Result<(), String> {
    write_entry_in(&*store::open(&locate(path)?.0)?, path, entry)
}

/// `write_entry` to a ledger already open.
pub(crate) fn write_entry_in(store: &store::Store, path: &Path, entry: &JudgedEntry) -> Result<(), String> {
    let (_, key) = locate(path)?;
    store.write(&key, &(serde_json::to_string_pretty(entry).unwrap() + "\n"))
}

/// Where a ledger file is, as a person reads it: `.probata/ledger/<key>` or `refs/probata/ledger:<key>`.
pub fn shown(path: &Path) -> String {
    match locate(path) {
        Ok((root, key)) => store::open(&root).map(|s| s.shown(&key)).unwrap_or(key),
        Err(_) => path.display().to_string(),
    }
}

/// Reads the remote's ledger before a command that writes, so that what a teammate passed does
/// not run again. Returns what to tell the user.
pub fn fetch(root: &Path) -> Result<Vec<String>, String> {
    store::open(root)?.fetch()
}

/// Saves what a command wrote and shares it. Returns what to tell the user.
pub fn finish(root: &Path) -> Result<Vec<String>, String> {
    store::open(root)?.finish()
}

/// What `status` says about sharing: results not shared yet, a remote not read yet.
pub fn sharing(root: &Path) -> Result<Vec<String>, String> {
    store::open(root)?.sharing()
}

/// Removes the `adequate/` folder of every component of the ledger under `root`, which earlier
/// versions wrote, and returns each one removed, as `shown` names it, in order.
pub fn retire_adequate(root: &Path) -> Result<Vec<String>, String> {
    let s = store::open(root)?;
    let mut retired = std::collections::BTreeSet::new();
    for key in s.keys()? {
        let mut parts = key.splitn(3, '/');
        if let (Some(component), Some("adequate"), Some(_)) = (parts.next(), parts.next(), parts.next()) {
            s.remove(&key)?;
            retired.insert(s.shown(&format!("{component}/adequate")));
        }
    }
    Ok(retired.into_iter().collect())
}

/// A JSON file of Probata's own outside the ledger (the run cache), or its default when there is none.
pub fn read_file<T: for<'a> Deserialize<'a> + Default>(path: &Path) -> Result<T, String> {
    match std::fs::read_to_string(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(format!("{}: {e}", path.display())),
        Ok(s) => serde_json::from_str(&s).map_err(|e| format!("{}: not a file Probata can read: {e}", path.display())),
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
    read_judged_in(&*store::open(&locate(path)?.0)?, path)
}

/// `read_judged` from a ledger already open.
pub(crate) fn read_judged_in(store: &store::Store, path: &Path) -> Result<JudgedEntry, String> {
    let Some(text) = read_text_in(store, path)? else {
        return Ok(JudgedEntry { format: FORMAT, ..Default::default() });
    };
    let unreadable = |why: String| format!("{}: not a ledger entry Probata can read: {why}", shown(path));
    let entry: JudgedEntry = serde_json::from_str(&text).map_err(|e| unreadable(e.to_string()))?;
    check(&entry)
        .and_then(|()| match entry.entries.iter().any(|j| j.verdict == "incomplete") {
            true => Err("`incomplete` is a verdict of a method check only".into()),
            false => Ok(()),
        })
        .map_err(unreadable)?;
    Ok(entry)
}

/// Writes a JSON file of Probata's own outside the ledger, whole or not at all.
pub fn write_file<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    write_file_text(path, &(serde_json::to_string_pretty(value).unwrap() + "\n"))
}

pub(crate) fn write_file_text(path: &Path, text: &str) -> Result<(), String> {
    std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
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
    let lists = theirs.lists.iter().chain(&ours.lists).map(|(k, v)| (k.clone(), v.clone())).collect();
    let mut joined = JudgedEntry { format: FORMAT, entries, lists };
    joined.prune();
    joined
}

pub fn add_judgement(entry: &mut JudgedEntry, j: Judgement) {
    entry.format = FORMAT;
    entry.entries.retain(|e| e.fingerprint != j.fingerprint);
    for older in &mut entry.entries {
        older.inputs.clear();
    }
    entry.entries.insert(0, j);
    entry.entries.truncate(KEEP);
    entry.prune();
}

/// A ledger entry Probata can read: no unknown field, its format, verdicts it knows.
pub(crate) fn parse_text(text: &str) -> Option<JudgedEntry> {
    serde_json::from_str::<JudgedEntry>(text).ok().filter(|e| check(e).is_ok())
}

/// The join of two texts of one ledger file, ending in a newline: what the store writes where both
/// sides changed a file.
pub fn join_texts(ours: &str, theirs: &str) -> Result<String, String> {
    match (parse_text(ours), parse_text(theirs)) {
        (Some(a), Some(b)) => Ok(serde_json::to_string_pretty(&join_judged(&a, &b)).unwrap() + "\n"),
        _ => Err("invalid_ledger: one side is not a ledger entry Probata can read".into()),
    }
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
        write_entry(&file, &JudgedEntry { format: FORMAT, entries: vec![Judgement { fingerprint: passed, verdict: "met".into(), evidence: vec![], inputs: vec![], model: None, reads: None }], ..Default::default() }).unwrap();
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
            add_judgement(&mut entry, Judgement { fingerprint: fp.into(), verdict: "met".into(), evidence: vec![], inputs, model: None, reads: None });
        }
        assert_eq!((entry.entries[0].inputs.len(), entry.entries[1].inputs.len()), (4, 0));
        let text = serde_json::to_string(&entry).unwrap();
        assert!(!text.contains(r#""inputs":[]"#), "{text}");
    }

    fn s(p: &[&str]) -> JudgedEntry {
        JudgedEntry { format: 1, entries: p.iter().map(|x| Judgement { fingerprint: x.to_string(), verdict: "met".into(), evidence: vec![], inputs: vec![], model: None, reads: None }).collect(), ..Default::default() }
    }

    fn fps(e: &JudgedEntry) -> Vec<&str> {
        e.entries.iter().map(|j| j.fingerprint.as_str()).collect()
    }

    // spec: ledger/merging-branches-keeps-recent-passes-and-preserves-objections/keep-recent-passes-from-both-branches [unit]
    #[test]
    fn entries_join_alternating_newest_first_and_keep_sixty_four() {
        assert_eq!(fps(&join_judged(&s(&["a2", "a1", "base"]), &s(&["b1", "base"]))), ["a2", "b1", "a1", "base"]);
        assert_eq!(KEEP, 64);
        let many: Vec<String> = (0..70).map(|i| format!("x{i}")).collect();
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
        let j = |v: &str, e: &str| JudgedEntry { format: 1, entries: vec![Judgement { fingerprint: "f".into(), verdict: v.into(), evidence: vec![e.into()], inputs: vec![], model: None, reads: None }], ..Default::default() };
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

    // spec: ledger/merging-branches-keeps-recent-passes-and-preserves-objections/keep-recent-passes-from-both-branches [unit]
    #[test]
    fn a_join_keeps_the_read_list_of_every_entry_and_no_other() {
        let entry = |fingerprint: &str, read: &str| {
            let mut e = JudgedEntry { format: FORMAT, ..Default::default() };
            let pass = Judgement { fingerprint: fingerprint.into(), verdict: "met".into(), evidence: vec![], inputs: vec![], model: None, reads: None };
            e.add_with_reads(pass, &[read.to_string()]);
            e
        };
        let joined = join_judged(&entry("a", "a.rs"), &entry("b", "b.rs"));
        let read: Vec<_> = joined.entries.iter().map(|j| joined.read_list(j)).collect();
        assert_eq!(read, [["a.rs".to_string()], ["b.rs".to_string()]]);
        let same = join_judged(&entry("a", "a.rs"), &entry("a", "a.rs"));
        assert_eq!((same.entries.len(), same.lists.len()), (1, 1));
        let mut replaced = entry("a", "a.rs");
        replaced.add_with_reads(entry("a", "b.rs").entries.remove(0), &["b.rs".to_string()]);
        assert_eq!(replaced.lists.values().collect::<Vec<_>>(), [&vec!["b.rs".to_string()]]);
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
        let root = base.join(format!("probata-ledger-format-{}", std::process::id()));
        let dir = root.join(".probata/ledger");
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
        assert_eq!(read_judged(&dir.join("none.json")).unwrap(), JudgedEntry { format: FORMAT, entries: vec![], ..Default::default() });
        let _ = std::fs::remove_dir_all(&root);
    }

    // spec: ledger/merging-branches-keeps-recent-passes-and-preserves-objections/refuse-unknown-ledger-fields [unit]
    #[test]
    fn a_merge_reads_the_inputs_of_the_first_entry_from_ours_and_else_from_theirs() {
        let input = |id: &str| Input { role: "implementation".into(), id: id.into(), digest: "d".into() };
        let entry = |fingerprint: &str, inputs: Vec<Input>| JudgedEntry { format: FORMAT, entries: vec![Judgement { fingerprint: fingerprint.into(), verdict: "met".into(), evidence: vec![], inputs, model: None, reads: None }], ..Default::default() };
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
        let entry = |fingerprint: &str, id: &str| Judgement { fingerprint: fingerprint.into(), verdict: "met".into(), evidence: vec![], inputs: vec![input(id)], model: None, reads: None };
        let ours = JudgedEntry { format: FORMAT, entries: vec![entry("a", "a.rs")], ..Default::default() };
        let theirs = JudgedEntry { format: FORMAT, entries: vec![entry("b", "b.rs")], ..Default::default() };
        let joined = join_judged(&ours, &theirs);
        assert_eq!(joined.entries.iter().map(|e| e.fingerprint.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(joined.entries[0].inputs, vec![input("a.rs")]);
        assert!(joined.entries[1].inputs.is_empty());
    }
}
