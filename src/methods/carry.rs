// implements: ledger
//! What passed in a project, kept while `probata migrate` writes it in another form: read before the
//! files change, and recorded after at the fingerprints they have then.
use super::*;

/// Where a result belongs: the rule or event, and for a convention the rule it is checked on.
type Place = (String, Option<String>);

#[derive(Default)]
pub(crate) struct Kept {
    /// The tests of a unit, when every one passed: the marks they were found by, and their evidence.
    tests: BTreeMap<Place, (BTreeSet<(String, u32)>, Vec<String>)>,
    /// The judgments of a unit, by kind.
    judgments: BTreeMap<(Place, String), Judgement>,
    /// The review of each parent rule.
    reviews: BTreeMap<String, Judgement>,
}

impl Kept {
    pub fn len(&self) -> usize {
        self.tests.len() + self.judgments.len() + self.reviews.len()
    }
}

fn found(links: &[Link]) -> impl Iterator<Item = (String, u32)> {
    links.iter().map(|l| (l.file.clone(), l.line))
}

/// The results that hold now. A unit that several methods tested passed only if it did with all of them.
pub(crate) fn collect(cx: &Context) -> Result<Kept, String> {
    let mut kept = Kept::default();
    for e in evaluations(cx, None)? {
        let unit = &e.status.reference;
        let places: BTreeSet<Option<String>> = e.checks.iter().map(|(_, c, _)| c.on.clone()).collect();
        for on in places {
            if e.items.iter().any(|i| i.on == on && matches!(i.kind, "test" | "untested" | "unrun")) {
                continue;
            }
            let (mut marks, mut evidence) = (BTreeSet::new(), vec![]);
            for (_, check, _) in e.checks.iter().filter(|(_, c, _)| c.on == on) {
                marks.extend(found(&check.links));
                evidence.extend(recorded(cx, check)?.into_iter().flat_map(|j| j.evidence));
            }
            kept.tests.insert((unit.clone(), on), (marks, evidence));
        }
        for j in e.judgments.iter().filter(|j| j.missing.is_none()) {
            let Some(judged) = read_entry(cx, &j.path)?.entries.into_iter().find(|r| r.fingerprint == j.fingerprint) else { continue };
            let at = ((unit.clone(), j.on.clone()), cx.model.judged[&j.method].kind.clone());
            if judged.verdict != "met" || !kept.judgments.contains_key(&at) {
                kept.judgments.insert(at, judged);
            }
        }
    }
    for (c, r) in parents(cx) {
        let review = crate::reviews::composition(cx, c, r)?;
        let at = review.carried.as_ref().unwrap_or(&review.fingerprint);
        if let Some(judged) = ledger::read_judged_in(cx.ledger()?, &review.path)?.entries.into_iter().find(|j| j.fingerprint == *at) {
            kept.reviews.insert(format!("{}/{}", c.id, r.id), judged);
        }
    }
    Ok(kept)
}

fn parents<'a>(cx: &Context<'a>) -> impl Iterator<Item = (&'a Component, &'a Rule)> {
    cx.model.components.values().flat_map(|c| c.rules.iter().filter(|r| r.has_children).map(move |r| (c, r)))
}

fn put(cx: &Context, path: &Path, fingerprint: &str, inputs: &[ledger::Input], judged: Judgement) -> Result<(), String> {
    let store = cx.ledger()?;
    let mut entry = ledger::read_judged_in(store, path)?;
    ledger::add_judgement(&mut entry, Judgement { fingerprint: fingerprint.into(), inputs: vec![], ..judged });
    ledger::remember(store, path, fingerprint, inputs)?;
    ledger::write_entry_in(store, path, &entry)
}

/// Records `kept` at the fingerprints of the project as it is now, and returns how many results have
/// a place in it. A test found by a mark that was not read before has not passed.
pub(crate) fn restore(cx: &Context, mut kept: Kept) -> Result<usize, String> {
    let all = kept.len();
    for e in evaluations(cx, None)? {
        let unit = &e.status.reference;
        for (_, check, _) in &e.checks {
            let at = (unit.clone(), check.on.clone());
            if kept.tests.get(&at).is_some_and(|(marks, _)| found(&check.links).all(|l| marks.contains(&l))) {
                let (_, evidence) = kept.tests.remove(&at).unwrap_or_default();
                record(cx, check, "met", evidence)?;
            }
        }
        for j in e.judgments.iter().filter(|j| j.missing.is_none()) {
            if let Some(judged) = kept.judgments.remove(&((unit.clone(), j.on.clone()), j.method.clone())) {
                put(cx, &j.path, &j.fingerprint, &j.inputs, judged)?;
            }
        }
    }
    for (c, r) in parents(cx) {
        if let Some(judged) = kept.reviews.remove(&format!("{}/{}", c.id, r.id)) {
            let review = crate::reviews::composition(cx, c, r)?;
            put(cx, &review.path, &review.fingerprint, &review.inputs, judged)?;
        }
    }
    settle(cx, None)?;
    save(cx)?;
    Ok(all - kept.len())
}
