// implements: ledger
//! What verified each component: one line per component with the states at which every test of it
//! passed, newest first, at most `KEEP_STATES`. The oldest goes when there is no room, but never the one
//! the component has on the default branch (`crate::mainline`).
//!
//!   _components-2/<xx>.txt   <component> <state> [<state>…]
//!
//! `xx` are the first two hexadecimal digits of the BLAKE3 of the component's id, so components
//! verified in parallel rarely share a file. Lines are in order of component, one per line.

use std::collections::{BTreeMap, BTreeSet};

use super::store::Store;

/// The folder of the lines. No component has this id: an id holds no underscore.
pub const FOLDER: &str = "_components-2";
/// How many states a component keeps, so branches that verify in parallel do not undo each other.
pub const KEEP_STATES: usize = 16;
/// The hexadecimal digits of a state.
pub const STATE: usize = 24;

pub type Lines = BTreeMap<String, Vec<String>>;

/// The file that holds the line of `component`.
pub fn key(component: &str) -> String {
    format!("{FOLDER}/{}.txt", &blake3::hash(component.as_bytes()).to_hex()[..2])
}

/// Whether `key` is a file of lines.
pub(crate) fn is_key(key: &str) -> bool {
    key.ends_with(".txt") && key.rsplit('/').nth(1) == Some(FOLDER)
}

/// What the path of a file of lines starts with, before the ledger's folder.
pub(crate) fn prefix(path: &str) -> &str {
    path.rfind(&format!("{FOLDER}/")).map_or("", |at| &path[..at])
}

pub fn parse(text: &str) -> Result<Lines, String> {
    parse_within(text, KEEP_STATES)
}

/// `parse` of a file as this process holds it: the join of two may have twice the states until it is
/// saved.
pub(crate) fn parse_joined(text: &str) -> Result<Lines, String> {
    parse_within(text, 2 * KEEP_STATES)
}

/// Whether `text` is a state: `STATE` lowercase hexadecimal digits.
pub(crate) fn is_state(text: &str) -> bool {
    text.len() == STATE && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn parse_within(text: &str, most: usize) -> Result<Lines, String> {
    let mut lines = Lines::new();
    for line in text.lines() {
        let mut words = line.split(' ');
        let component = words.next().unwrap_or_default().to_string();
        let states: Vec<String> = words.map(str::to_string).collect();
        if component.is_empty() || states.is_empty() || states.len() > most || !states.iter().all(|s| is_state(s)) {
            return Err(format!("`{line}` is not `<component> <state>…`"));
        }
        if lines.insert(component.clone(), states).is_some() {
            return Err(format!("`{component}` has two lines"));
        }
    }
    Ok(lines)
}

pub fn text(lines: &Lines) -> String {
    lines.iter().filter(|(_, states)| !states.is_empty()).map(|(component, states)| format!("{component} {}\n", states.join(" "))).collect()
}

/// The join of two versions of a file against their common base, line by line: a line only one side
/// changed is that side's; one both changed has the states of each side in turn, newest first, without
/// those either side took out. A line may then hold more than `KEEP_STATES`: `trimmed` before writing it.
pub fn join(base: &str, ours: &str, theirs: &str) -> Result<String, String> {
    let (base, ours, theirs) = (parse(base)?, parse(ours)?, parse(theirs)?);
    let mut joined = Lines::new();
    for component in ours.keys().chain(theirs.keys()) {
        let of = |lines: &Lines| lines.get(component).cloned().unwrap_or_default();
        let (was, a, b) = (of(&base), of(&ours), of(&theirs));
        let states = if a == b || b == was {
            a
        } else if a == was {
            b
        } else {
            let mut states = super::alternate(&a, &b, usize::MAX, String::clone);
            states.retain(|s| !was.contains(s) || (a.contains(s) && b.contains(s)));
            states
        };
        joined.insert(component.clone(), states);
    }
    Ok(text(&joined))
}

/// Takes the oldest states out until there are `KEEP_STATES`, and never `main`.
fn trim(states: &mut Vec<String>, main: Option<&str>) {
    while states.len() > KEEP_STATES {
        let Some(oldest) = states.iter().rposition(|s| Some(s.as_str()) != main) else { return };
        states.remove(oldest);
    }
}

/// The components whose line in a joined file has more states than it keeps.
pub(crate) fn over(text: &str) -> Vec<String> {
    parse_joined(text).unwrap_or_default().into_iter().filter(|(_, states)| states.len() > KEEP_STATES).map(|(component, _)| component).collect()
}

/// A joined file with the states each line keeps. `main` has the state of each component on the default
/// branch, for those that are there.
pub(crate) fn trimmed(text: &str, main: &BTreeMap<String, String>) -> Result<String, String> {
    let mut lines = parse_joined(text)?;
    lines.iter_mut().for_each(|(component, states)| trim(states, main.get(component).map(String::as_str)));
    Ok(self::text(&lines))
}

/// A joined file whose lines with too many states leave out those only `theirs` has.
pub(crate) fn without_theirs(text: &str, ours: &Lines, theirs: &Lines) -> Result<String, String> {
    let mut lines = parse_joined(text)?;
    for (component, states) in lines.iter_mut().filter(|(_, states)| states.len() > KEEP_STATES) {
        let has = |side: &Lines, state: &String| side.get(component).is_some_and(|states| states.contains(state));
        states.retain(|s| has(ours, s) || !has(theirs, s));
    }
    Ok(self::text(&lines))
}

fn read(store: &Store, component: &str) -> Result<Lines, String> {
    Ok((*store.lines(&key(component))?).clone())
}

/// The states at which every test of `component` passed, newest first.
pub fn states(store: &Store, component: &str) -> Result<Vec<String>, String> {
    Ok(store.lines(&key(component))?.get(component).cloned().unwrap_or_default())
}

/// The components of `states`, each with a state, whose line has no room for it: adding it takes
/// another one out.
pub(crate) fn full(store: &Store, states: &BTreeMap<String, String>) -> Result<BTreeSet<String>, String> {
    let mut full = BTreeSet::new();
    for (component, state) in states {
        let held = self::states(store, component)?;
        if held.len() >= KEEP_STATES && !held.contains(state) {
            full.insert(component.clone());
        }
    }
    Ok(full)
}

/// Records that every test of `component` passed at `state`, and returns how many states it holds.
/// When the line has no room the oldest goes, other than `main`, the state on the default branch.
pub fn add(store: &Store, component: &str, state: &str, main: Option<&str>) -> Result<usize, String> {
    let mut lines = read(store, component)?;
    let states = lines.entry(component.to_string()).or_default();
    if !states.iter().any(|s| s == state) {
        states.insert(0, state.to_string());
        trim(states, main);
    }
    let held = states.len();
    store.write(&key(component), &text(&lines))?;
    Ok(held)
}

/// Takes `state` out of the line of `component`: a test of it failed there.
pub fn remove(store: &Store, component: &str, state: &str) -> Result<(), String> {
    let mut lines = read(store, component)?;
    lines.entry(component.to_string()).or_default().retain(|s| s != state);
    let left = text(&lines);
    let key = key(component);
    if left.is_empty() { store.remove(&key) } else { store.write(&key, &left) }
}

/// Whether `files`, a ledger by key, says that every test of `component` passed at `state`.
pub(crate) fn holds(files: &BTreeMap<String, String>, component: &str, state: &str) -> bool {
    files.get(&key(component)).and_then(|text| parse(text).ok())
        .is_some_and(|lines| lines.get(component).is_some_and(|states| states.iter().any(|s| s == state)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(digit: char) -> String {
        digit.to_string().repeat(STATE)
    }

    fn line(component: &str, digits: &str) -> String {
        format!("{component} {}\n", digits.chars().map(s).collect::<Vec<_>>().join(" "))
    }

    // spec: ledger/a-component-keeps-the-last-states-its-tests-passed-at
    #[test]
    fn a_line_only_one_side_changed_is_that_side_s() {
        let base = line("cart", "1") + &line("shop", "1");
        let ours = line("cart", "21") + &line("shop", "1");
        let theirs = line("cart", "1") + &line("pay", "7") + &line("shop", "31");
        assert_eq!(join(&base, &ours, &theirs).unwrap(), line("cart", "21") + &line("pay", "7") + &line("shop", "31"));
        assert_eq!(join(&base, &line("cart", "1"), &base).unwrap(), line("cart", "1"), "what one side took out stays out");
    }

    // spec: ledger/a-component-keeps-the-last-states-its-tests-passed-at
    #[test]
    fn a_line_both_sides_changed_keeps_the_newest_of_each_and_nothing_either_took_out() {
        assert_eq!(join(&line("shop", "1"), &line("shop", "21"), &line("shop", "31")).unwrap(), line("shop", "231"));
        assert_eq!(join(&line("shop", "1"), &line("shop", "2"), &line("shop", "31")).unwrap(), line("shop", "23"), "a state that failed on one side is gone");
        assert_eq!(join("", &line("shop", "1234"), &line("shop", "5678")).unwrap(), line("shop", "15263748"));
        assert_eq!(join(&line("shop", "1"), "", &line("shop", "21")).unwrap(), line("shop", "2"));
    }

    // spec: ledger/a-component-keeps-the-last-states-its-tests-passed-at
    #[test]
    fn a_file_with_anything_else_is_refused() {
        for bad in ["shop", "shop abc", &line("shop", "0123456789abcdef0"), &(line("shop", "1") + &line("shop", "2")), "\n", &format!("shop  {}", s('1'))] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
        assert_eq!(text(&parse(&line("shop", "0123456789abcdef")).unwrap()), line("shop", "0123456789abcdef"));
    }

    // spec: ledger/the-state-of-the-default-branch-is-never-pushed-out
    #[test]
    fn a_joined_line_loses_its_oldest_states_and_never_the_one_of_the_default_branch() {
        let joined = line("cart", "12") + &format!("shop {}\n", (0..20).map(|n| format!("{n:024x}")).collect::<Vec<_>>().join(" "));
        assert_eq!(over(&joined), ["shop"]);
        let kept = |main: &BTreeMap<String, String>| parse(&trimmed(&joined, main).unwrap()).unwrap()["shop"].iter().map(|s| u32::from_str_radix(s, 16).unwrap()).collect::<Vec<_>>();
        assert_eq!(kept(&BTreeMap::new()), (0..16).collect::<Vec<_>>());
        let main = BTreeMap::from([("shop".to_string(), format!("{:024x}", 18))]);
        assert_eq!(kept(&main), (0..15).chain([18]).collect::<Vec<_>>());
    }
}
