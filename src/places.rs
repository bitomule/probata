//! Where a rule can be seen, and whether its methods look there.
//!
//! Places are ordered: `test` < `snapshot` < `app`. A method sees one place (`test` unless it
//! says `sees …`) and every place below it. A rule is seen in its own place, else its
//! component's, else `test`. A rule whose methods all look below its place is a `check` error.
//! The place never enters a fingerprint: it is checked again on every reading.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::{Value, json};

use crate::diag::{Diagnostic, Pos};
use crate::model::{Component, Model, Rule};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    Test,
    Snapshot,
    App,
}

pub const PLACES: &str = "test, snapshot or app";

impl Place {
    pub fn parse(s: &str) -> Option<Place> {
        match s {
            "test" => Some(Place::Test),
            "snapshot" => Some(Place::Snapshot),
            "app" => Some(Place::App),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Place::Test => "test",
            Place::Snapshot => "snapshot",
            Place::App => "app",
        }
    }
}

/// The highest place a method sees.
pub fn sees(model: &Model, method: &str) -> Place {
    model.sees.get(method).copied().unwrap_or(Place::Test)
}

/// The highest place a judgement sees: a capture or a video shows the running screen, an agent
/// or a person reads the test.
pub fn judgement_sees(by: &str) -> Place {
    match by {
        "capture" | "video" => Place::App,
        _ => Place::Test,
    }
}

/// Where a rule is seen, and whether the rule or its component said so.
pub fn rule_place(c: &Component, r: &Rule) -> (Place, &'static str) {
    match (r.seen_in, c.seen_in.as_ref()) {
        (Some(p), _) => (p, "rule"),
        (None, Some((p, _))) => (*p, "component"),
        (None, None) => (Place::Test, "default"),
    }
}

fn err(out: &mut Vec<Diagnostic>, file: &str, line: u32, code: &'static str, message: String) {
    let mut d = Diagnostic::error(Pos { line, col: 1 }, code, message);
    d.file = file.to_string();
    out.push(d);
}

pub fn check(model: &Model) -> Vec<Diagnostic> {
    let mut out = vec![];
    for c in model.components.values() {
        for r in &c.rules {
            let reference = format!("{}/{}", c.id, r.id);
            let Some(methods) = r.methods() else {
                if let Some(j) = &r.judged {
                    let (place, _) = rule_place(c, r);
                    let seen = judgement_sees(&j.by);
                    if seen < place {
                        err(&mut out, &r.loc.file, r.loc.line, "P132", format!(
                            "rule `{reference}` is seen in `{}`, but a judgement by {} looks at `{}`: judge it by capture or video, or move it to a component seen in `{}`",
                            place.as_str(),
                            j.by,
                            seen.as_str(),
                            seen.as_str()
                        ));
                    }
                } else if r.seen_in.is_some() {
                    err(&mut out, &r.loc.file, r.loc.line, "P131", format!(
                        "rule `{reference}` has no methods, so nothing proves it anywhere: give `seen in` to the rules that verify it, or to the component"
                    ));
                }
                continue;
            };
            if r.seen_in.is_none() && c.seen_in.is_none() && !c.screens.is_empty() {
                err(&mut out, &r.loc.file, r.loc.line, "P130", format!(
                    "rule `{reference}` needs a place because component `{}` has screens: add `seen in: test|snapshot|app` to the rule, or `seen in <place>` to the component",
                    c.id
                ));
                continue;
            }
            let (place, _) = rule_place(c, r);
            let methods: Vec<&str> = methods.filter(|m| *m != "manual").collect();
            let best = methods.iter().map(|m| sees(model, m)).max().unwrap_or(Place::Test);
            if best < place {
                let seen: Vec<String> = methods.iter().map(|m| format!("{m} sees {}", sees(model, m).as_str())).collect();
                err(&mut out, &r.loc.file, r.loc.line, "P132", format!(
                    "rule `{reference}` is seen in `{}`, but its methods look lower ({}): add a method that sees `{}` or above",
                    place.as_str(),
                    if seen.is_empty() { "none".to_string() } else { seen.join(", ") },
                    place.as_str()
                ));
            }
        }
    }
    out
}

/// The places of methods, components and rules, as `validate`, `graph` and `view` print them.
pub fn json(model: &Model) -> Value {
    let methods: BTreeMap<&str, &str> =
        model.methods.keys().filter(|m| m.as_str() != "manual").map(|m| (m.as_str(), sees(model, m).as_str())).collect();
    let mut components = BTreeMap::new();
    let mut rules = BTreeMap::new();
    for c in model.components.values() {
        if c.seen_in.is_some() || !c.screens.is_empty() {
            components.insert(c.id.as_str(), json!({
                "seen_in": c.seen_in.as_ref().map(|(p, _)| p.as_str()),
                "screens": c.screens.iter().map(|s| &s.0).collect::<Vec<_>>(),
            }));
        }
        for r in c.rules.iter().filter(|r| r.methods().is_some() || r.judged.is_some()) {
            let (place, from) = rule_place(c, r);
            rules.insert(format!("{}/{}", c.id, r.id), json!({ "seen_in": place.as_str(), "from": from }));
        }
    }
    json!({ "methods": methods, "components": components, "rules": rules })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(src: &str) -> Vec<(String, u32)> {
        let (_, diags) = crate::analyze(&[("x.probata".into(), src.into())]);
        diags.iter().map(|d| (d.code.to_string(), d.pos.line)).collect()
    }

    const METHODS: &str = "component x;\n\nmethod unit;\nmethod shots sees snapshot;\nmethod flow sees app;\n";

    fn rule(seen: &str, verify: &str) -> String {
        format!("{METHODS}\nrule \"Shows the total\" {{\n  when: \"w\"\n  then: \"t\"\n  verify: [{verify}]\n{seen}}}\n")
    }

    // spec: verification/places-are-read [unit]
    #[test]
    fn places_are_read_from_methods_rules_and_components() {
        let src = "component x {\n  owns \"src/\"\n  seen in snapshot\n  screens [cart, checkout]\n}\n\nmethod unit uses bazel/test sees snapshot;\nmethod plain;\n\nrule \"Own\" {\n  when: \"w\"\n  then: \"t\"\n  verify: [unit]\n  seen in: test\n}\n\nrule \"Inherited\" {\n  when: \"w\"\n  then: \"t\"\n  verify: [unit]\n}\n";
        let (model, diags) = crate::analyze(&[("x.probata".into(), src.into())]);
        assert!(diags.iter().all(|d| d.code != "P130" && d.code != "P131" && d.code != "P132" && d.code != "P119"), "{diags:?}");
        let c = &model.components["x"];
        assert_eq!(c.screens.iter().map(|s| s.0.as_str()).collect::<Vec<_>>(), ["cart", "checkout"]);
        assert_eq!(model.bindings["unit"], "bazel/test");
        let v = json(&model);
        assert_eq!(v["methods"], json!({ "unit": "snapshot", "plain": "test" }));
        assert_eq!(v["components"]["x"], json!({ "seen_in": "snapshot", "screens": ["cart", "checkout"] }));
        assert_eq!(v["rules"]["x/own"], json!({ "seen_in": "test", "from": "rule" }));
        assert_eq!(v["rules"]["x/inherited"], json!({ "seen_in": "snapshot", "from": "component" }));
    }

    // spec: verification/screens-need-a-place [unit]
    #[test]
    fn a_component_with_screens_needs_a_place_for_every_rule() {
        let with_screens = rule("", "unit").replace("component x;", "component x {\n  screens [cart]\n}");
        assert_eq!(codes(&with_screens), [("P130".to_string(), 9)]);
        assert!(codes(&rule("", "unit")).is_empty());
        let defaulted = with_screens.replace("screens [cart]", "screens [cart]\n  seen in test");
        assert!(codes(&defaulted).is_empty(), "{:?}", codes(&defaulted));
    }

    // spec: verification/invalid-places-and-screens [unit]
    #[test]
    fn unknown_places_and_invalid_screens_are_refused() {
        assert_eq!(codes(&rule("  seen in: browser\n", "unit")), [("P131".to_string(), 11)]);
        assert_eq!(codes(&rule("  seen in: \"app\"\n", "unit")), [("P131".to_string(), 11)]);
        assert_eq!(codes(&METHODS.replace("method flow sees app;", "method flow sees device;")), [("P131".to_string(), 5)]);
        assert_eq!(codes("component x {\n  seen in web\n}\n"), [("P131".to_string(), 2)]);
        assert_eq!(codes("component x;\n\nscreens [Cart];\n"), [("P131".to_string(), 3)]);
        assert_eq!(codes("component x;\n\nscreens [\"Task detail\"];\n"), [("P131".to_string(), 3)]);
        assert_eq!(codes("component x;\n\nscreens [cart, cart];\n"), [("P131".to_string(), 3)]);
        assert_eq!(codes("component x;\n\nscreens [];\n"), [("P131".to_string(), 3)]);
        assert_eq!(codes("component x;\n\nmethod manual sees app;\n"), [("P119".to_string(), 3)]);
    }

    // spec: verification/methods-must-see-the-place [unit]
    #[test]
    fn a_rule_proved_only_below_its_place_is_an_error() {
        for (seen, verify, want) in [
            ("snapshot", "unit", Some("P132")),
            ("snapshot", "unit, shots", None),
            ("snapshot", "flow", None),
            ("app", "shots", Some("P132")),
            ("app", "unit, shots, flow", None),
            ("test", "unit", None),
            ("app", "manual", Some("P132")),
        ] {
            let src = rule(&format!("  seen in: {seen}\n"), verify).replace("method unit;", "method unit;\nmethod manual;");
            let got: Vec<String> = codes(&src).into_iter().map(|c| c.0).collect();
            assert_eq!(got, want.into_iter().map(String::from).collect::<Vec<_>>(), "seen in {seen}, verify [{verify}]");
        }
        let (_, diags) = crate::analyze(&[("x.probata".into(), rule("  seen in: app\n", "unit, shots"))]);
        assert!(diags[0].message.contains("unit sees test, shots sees snapshot"), "{}", diags[0].message);
    }

    // spec: verification/grouping-rules-have-no-place [unit]
    #[test]
    fn a_rule_that_only_groups_others_takes_no_place() {
        let src = format!("{METHODS}\nrule \"Group\" {{\n  seen in: app\n\n  rule \"Child\" {{\n    when: \"w\"\n    then: \"t\"\n    verify: [flow]\n  }}\n}}\n");
        assert_eq!(codes(&src), [("P131".to_string(), 7)]);
    }

    // spec: verification/judgements-count-where-they-look [unit]
    #[test]
    fn a_capture_or_video_judgement_counts_anywhere_and_an_agent_or_person_only_in_test() {
        let classic = |by: &str| format!("component x {{\n  seen in app\n}}\n\nrule shows-total {{\n  says \"The summary shows the total.\";\n  judged by {by};\n  evidence \"shots/total.{ext}\";\n  criteria {{ \"The total includes shipping.\"; }}\n}}\n", ext = if by == "video" { "mp4" } else { "png" });
        assert!(codes(&classic("capture")).is_empty(), "{:?}", codes(&classic("capture")));
        assert!(codes(&classic("video")).is_empty(), "{:?}", codes(&classic("video")));
        let typed = |component: &str| format!("{component}\n\nrule \"Reads well\": judge {{\n  looks at: \"the order summary\"\n  evidence: [\"shots/*.png\"]\n  criteria: [\"The total includes shipping.\"]\n}}\n");
        assert!(codes(&typed("component x;")).is_empty(), "{:?}", codes(&typed("component x;")));
        assert!(codes(&typed("component x {\n  seen in test\n}")).is_empty());
        assert_eq!(codes(&typed("component x {\n  seen in snapshot\n}")), [("P132".to_string(), 5)]);
        assert_eq!(codes(&typed("component x {\n  seen in app\n}")), [("P132".to_string(), 5)]);
    }

    // spec: verification/places-stay-out-of-fingerprints [unit]
    #[test]
    fn the_place_stays_out_of_the_rule_fingerprint() {
        let hash = |src: String| {
            let (model, diags) = crate::analyze(&[("x.probata".into(), src)]);
            assert!(diags.is_empty(), "{diags:?}");
            crate::verify::rule_hash(&model.components["x"].rules[0])
        };
        let plain = hash(rule("", "unit, flow"));
        assert_eq!(hash(rule("  seen in: app\n", "unit, flow")), plain);
        assert_eq!(hash(rule("  seen in: snapshot\n", "unit, flow")), plain);
        assert_ne!(hash(rule("", "unit, flow").replace("then: \"t\"", "then: \"u\"")), plain);
    }
}
