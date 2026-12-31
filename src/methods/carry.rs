// implements: ledger
//! What was judged in a project, kept while `probata migrate` writes it in another form: read before the
//! files change, and recorded after at the fingerprints they have then.
use super::*;

/// Where a result belongs: the rule or event, and for a convention the rule it is checked on.
type Place = (String, Option<String>);

#[derive(Default)]
pub(crate) struct Kept {
    /// The judgments of a unit, by kind.
    judgments: BTreeMap<(Place, String), Judgement>,
    /// The ledger files of the tests, by the names their runners had.
    tests: Vec<String>,
}

impl Kept {
    pub fn len(&self) -> usize {
        self.judgments.len()
    }
}

/// The judgments that hold now.
pub(crate) fn collect(cx: &Context) -> Result<Kept, String> {
    let mut kept = Kept { tests: retired(cx)?, ..Default::default() };
    for e in evaluations(cx, None)? {
        let unit = &e.status.reference;
        for j in e.judgments.iter().filter(|j| j.missing.is_none()) {
            let Some(judged) = read_entry(cx, &j.path)?.entries.into_iter().find(|r| r.fingerprint == j.fingerprint) else { continue };
            let at = ((unit.clone(), j.on.clone()), cx.model.judged[&j.method].kind.clone());
            if judged.verdict != "met" || !kept.judgments.contains_key(&at) {
                kept.judgments.insert(at, judged);
            }
        }
    }
    Ok(kept)
}

fn put(cx: &Context, path: &Path, fingerprint: &str, inputs: &[ledger::Input], judged: Judgement) -> Result<(), String> {
    let store = cx.ledger()?;
    let mut entry = ledger::read_judged_in(store, path)?;
    ledger::add_judgement(&mut entry, Judgement { fingerprint: fingerprint.into(), inputs: vec![], ..judged });
    ledger::remember(store, path, fingerprint, inputs)?;
    ledger::write_entry_in(store, path, &entry)
}

/// Records `kept` at the fingerprints of the project as it is now, and returns how many results have
/// a place in it.
pub(crate) fn restore(cx: &Context, mut kept: Kept) -> Result<usize, String> {
    let all = kept.len();
    for e in evaluations(cx, None)? {
        let unit = &e.status.reference;
        for j in e.judgments.iter().filter(|j| j.missing.is_none()) {
            if let Some(judged) = kept.judgments.remove(&((unit.clone(), j.on.clone()), j.method.clone())) {
                put(cx, &j.path, &j.fingerprint, &j.inputs, judged)?;
            }
        }
    }
    for key in &kept.tests {
        cx.ledger()?.remove(key)?;
    }
    retire(cx)?;
    save(cx)?;
    Ok(all - kept.len())
}
