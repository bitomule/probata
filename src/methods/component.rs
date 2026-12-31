// implements: verification
//! What a component is made of: its rules, the code marked as implementing it or one of its rules, its tests and
//! the contracts of the components it depends on. Two sides of a merge cross when both change it. No result
//! rests on it.
use super::*;

/// The files marked as implementing the component or one of its rules.
fn code(cx: &Context, c: &Component) -> BTreeSet<String> {
    let below = format!("{}/", c.id);
    let of_rules = cx.direct.range(below.clone()..).take_while(|(reference, _)| reference.starts_with(&below));
    cx.direct.get(&c.id).into_iter().chain(of_rules.map(|(_, files)| files)).flatten().cloned().collect()
}

/// Refuses a contract of a component `c` depends on that cannot be read.
pub(crate) fn readable_contracts(cx: &Context, c: &Component) -> Result<(), String> {
    for (dep, b) in super::contracts(cx, c) {
        let Some(path) = crate::boundaries::contract(b) else { continue };
        if !cx.counts(&path) {
            return Err(format!("contract `{path}` of boundary `{dep}/{}` is not a file that counts", b.id));
        }
        if cx.file_hash(&path) == MISSING {
            return Err(format!("contract `{path}` of boundary `{dep}/{}` is missing or unreadable", b.id));
        }
    }
    Ok(())
}

/// The digest of what a component is made of. Its rules, tests and code count by their content, not by their
/// names or paths.
pub(crate) fn state(cx: &Context, c: &Component) -> String {
    let mut inputs = Inputs::default();
    let mut tests = BTreeSet::new();
    for reference in verify::units_of(c) {
        let meaning = match verify::find_rule(cx.model, &reference) {
            Some(r) => match meaning_with_assets(cx, c, r) {
                Ok(m) => m.digest,
                // Evaluating the rule says so.
                Err(_) => continue,
            },
            None => match verify::find_event(cx.model, &reference) {
                Some((_, machine, event)) => verify::event_hash(machine, event),
                None => continue,
            },
        };
        inputs.add("meaning", reference.clone(), meaning.clone());
        for (method, locations) in cx.method_links.get(&reference).into_iter().flatten() {
            let files: BTreeSet<String> = locations.iter().filter_map(|l| l.rsplit_once(':')).map(|(file, _)| file.to_string()).collect();
            let mut digests: Vec<String> = files.iter().map(|f| cx.file_hash(f)).collect();
            digests.sort();
            inputs.add("check", format!("{reference}[{method}]"), digest(json!([meaning, method, digests])));
            tests.extend(files);
        }
    }
    for f in &tests {
        inputs.add("test", f, cx.file_hash(f));
    }
    for f in &code(cx, c) {
        inputs.add("implementation", f, cx.file_hash(f));
    }
    for (dep, b) in super::contracts(cx, c) {
        inputs.add("boundary", format!("{dep}/{}", b.id), digest(crate::rules::props_json(&b.props)));
        let Some(path) = crate::boundaries::contract(b) else { continue };
        let hash = cx.file_hash(&path);
        inputs.add("contract", path, hash);
    }
    inputs.state()
}
