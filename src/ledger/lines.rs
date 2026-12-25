// implements: ledger
//! What verified each component: one line per component with the states at which every test of it
//! passed, newest first, at most `KEEP_STATES`.
//!
//!   _components-2/<xx>.txt   <component> <state> [<state>…]
//!
//! `xx` are the first two hexadecimal digits of the BLAKE3 of the component's id, so components
//! verified in parallel rarely share a file. Lines are in order of component, one per line.

use std::collections::BTreeMap;

use super::store::Store;

/// The folder of the lines. No component has this id: an id holds no underscore.
pub const FOLDER: &str = "_components-2";
/// How many states a component keeps, so branches that verify in parallel do not undo each other.
pub const KEEP_STATES: usize = 4;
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

pub fn parse(text: &str) -> Result<Lines, String> {
    let mut lines = Lines::new();
    for line in text.lines() {
        let mut words = line.split(' ');
        let component = words.next().unwrap_or_default().to_string();
        let states: Vec<String> = words.map(str::to_string).collect();
        let state = |s: &String| s.len() == STATE && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        if component.is_empty() || states.is_empty() || states.len() > KEEP_STATES || !states.iter().all(state) {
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
/// changed is that side's; one both changed keeps the newest states of each side in turn, without
/// those either side took out.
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
            states.truncate(KEEP_STATES);
            states
        };
        joined.insert(component.clone(), states);
    }
    Ok(text(&joined))
}

fn read(store: &Store, component: &str) -> Result<Lines, String> {
    let key = key(component);
    let Some(text) = store.read(&key)? else { return Ok(Lines::new()) };
    parse(&text).map_err(|e| format!("invalid ledger: {}: {e}", store.shown(&key)))
}

/// The states at which every test of `component` passed, newest first.
pub fn states(store: &Store, component: &str) -> Result<Vec<String>, String> {
    Ok(read(store, component)?.remove(component).unwrap_or_default())
}

/// Records that every test of `component` passed at `state`, and returns how many states it holds.
pub fn add(store: &Store, component: &str, state: &str) -> Result<usize, String> {
    let mut lines = read(store, component)?;
    let states = lines.entry(component.to_string()).or_default();
    if !states.iter().any(|s| s == state) {
        states.insert(0, state.to_string());
        states.truncate(KEEP_STATES);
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

    // spec: ledger/a-component-keeps-the-last-states-its-tests-passed-at [unit]
    #[test]
    fn a_line_only_one_side_changed_is_that_side_s() {
        let base = line("cart", "1") + &line("shop", "1");
        let ours = line("cart", "21") + &line("shop", "1");
        let theirs = line("cart", "1") + &line("pay", "7") + &line("shop", "31");
        assert_eq!(join(&base, &ours, &theirs).unwrap(), line("cart", "21") + &line("pay", "7") + &line("shop", "31"));
        assert_eq!(join(&base, &line("cart", "1"), &base).unwrap(), line("cart", "1"), "what one side took out stays out");
    }

    // spec: ledger/a-component-keeps-the-last-states-its-tests-passed-at [unit]
    #[test]
    fn a_line_both_sides_changed_keeps_the_newest_of_each_and_nothing_either_took_out() {
        assert_eq!(join(&line("shop", "1"), &line("shop", "21"), &line("shop", "31")).unwrap(), line("shop", "231"));
        assert_eq!(join(&line("shop", "1"), &line("shop", "2"), &line("shop", "31")).unwrap(), line("shop", "23"), "a state that failed on one side is gone");
        assert_eq!(join("", &line("shop", "1234"), &line("shop", "5678")).unwrap(), line("shop", "1526"));
        assert_eq!(join(&line("shop", "1"), "", &line("shop", "21")).unwrap(), line("shop", "2"));
    }

    // spec: ledger/a-component-keeps-the-last-states-its-tests-passed-at [unit]
    #[test]
    fn a_file_with_anything_else_is_refused() {
        for bad in ["shop", "shop abc", &line("shop", "12345"), &(line("shop", "1") + &line("shop", "2")), "\n", &format!("shop  {}", s('1'))] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
        assert_eq!(text(&parse(&line("shop", "1234")).unwrap()), line("shop", "1234"));
    }
}
