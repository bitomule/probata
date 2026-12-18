// implements: verification
//! Conventions. A rule that says `Applies to: <adr>` is a convention: a rule like any other of the
//! component that owns the decision, which holds for every rule that rests on that decision
//! (`Rests on:` or `@decision:`, inherited by the scenarios below a tag). Those rules are its
//! **subjects**, computed from the specs alone: neither the convention nor its subjects name a
//! file. The files a check of a convention reads come from the marks: the tests whose `spec:`
//! marks cite the subject (or a rule under it) and the code whose `implements:` marks name it, its
//! parent or its component.
//!
//! Each automated method of a convention is one check per subject (`crate::methods`), recorded in
//! the ledger of the convention's component at `conventions/<convention>/<method>/<subject>.json`.

use crate::model::{Component, Model, Rule};

/// Whether `r` is a convention.
pub fn is_convention(r: &Rule) -> bool {
    r.applies_to.is_some()
}

/// The rules convention `r` of `c` is checked on: every rule of any component that rests on the
/// decision it applies to, in the order of the model, except `r` itself and the other conventions
/// of that decision.
pub fn subjects<'a>(model: &'a Model, c: &Component, r: &Rule) -> Vec<(&'a Component, &'a Rule)> {
    let Some(decision) = &r.applies_to else { return vec![] };
    let me = format!("{}/{}", c.id, r.id);
    let mut out = vec![];
    for sc in model.components.values() {
        for s in &sc.rules {
            let same = format!("{}/{}", sc.id, s.id) == me || s.applies_to.as_ref().is_some_and(|l| l.path == decision.path);
            if !same && s.rests_on.iter().any(|l| l.path == decision.path) {
                out.push((sc, s));
            }
        }
    }
    out
}

/// The conventions that apply to rule `s`: every convention whose decision `s` rests on, in the
/// order of the model.
pub fn applying_to<'a>(model: &'a Model, sc: &Component, s: &Rule) -> Vec<(&'a Component, &'a Rule)> {
    let me = format!("{}/{}", sc.id, s.id);
    let mut out = vec![];
    for c in model.components.values() {
        for r in c.rules.iter().filter(|r| is_convention(r)) {
            if subjects(model, c, r).iter().any(|(oc, o)| format!("{}/{}", oc.id, o.id) == me) {
                out.push((c, r));
            }
        }
    }
    out
}

/// Every convention of the model, with its component.
pub fn all(model: &Model) -> Vec<(&Component, &Rule)> {
    model.components.values().flat_map(|c| c.rules.iter().filter(|r| is_convention(r)).map(move |r| (c, r))).collect()
}

/// The ledger key of the check of `method` of convention `rule` of `component` on `subject`
/// (`component/rule`).
pub fn ledger_key(component: &str, rule: &str, method: &str, subject: &str) -> String {
    format!("{component}/conventions/{rule}/{method}/{subject}.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROJECT: (&str, &str) = ("probata.toml", "[method.unit]\n\n[method.lint]\n");

    fn analyze(files: &[(&str, &str)]) -> (Model, Vec<String>) {
        let mut sources: Vec<(String, String)> = vec![(PROJECT.0.into(), PROJECT.1.into())];
        sources.extend(files.iter().map(|(n, t)| (n.to_string(), t.to_string())));
        let (model, diags) = crate::analyze(&sources);
        (model, diags.iter().map(|d| format!("{}@{}:{}: {}", d.code, d.file, d.pos.line, d.message)).collect())
    }

    const ADR: &str = "---\ntitle: Amounts are whole cents\n---\nMoney is counted in whole cents, never in floating point.\n";

    const MONEY: &str = "Feature: Money\n\n  @lint\n  Scenario: Tests of an amount count cents\n    Applies to: amounts-in-cents\n    Rests on: amounts-in-cents\n    When a test proves a rule that rests on amounts in cents\n    Then it writes every amount as whole cents\n";

    fn subjects_of(model: &Model, reference: &str) -> Vec<String> {
        let (c, r) = reference.split_once('/').unwrap();
        let comp = &model.components[c];
        let rule = comp.rules.iter().find(|x| x.id == r).unwrap();
        subjects(model, comp, rule).into_iter().map(|(c, r)| format!("{}/{}", c.id, r.id)).collect()
    }

    // spec: language/authors-can-write-a-convention-once-for-every-rule-that-rests-on-a-decision/a-convention-applies-to-the-rules-that-rest-on-its-decision [unit]
    #[test]
    fn the_subjects_of_a_convention_are_the_rules_that_rest_on_its_decision() {
        // `@decision:` on a `Rule` is inherited by its scenarios; `Rests on:` names one rule.
        let cart = "@unit\nFeature: Cart\n\n  Scenario: Pay\n    When the buyer pays\n    Then the order is paid\n\n  Scenario: Refund\n    Rests on: money/amounts-in-cents\n    When the buyer asks for a refund\n    Then the whole amount is paid back\n\n  @decision:money/amounts-in-cents\n  Rule: Total\n\n    Scenario: With a coupon\n      When a coupon is applied\n      Then the total drops by its value\n\n    Scenario: With shipping\n      When shipping is added\n      Then the total grows by its price\n";
        let (model, diags) = analyze(&[("money/money.feature", MONEY), ("money/adr/amounts-in-cents.md", ADR), ("cart/cart.feature", cart), ("cart/cart.toml", "depends = [\"money\"]\n")]);
        assert!(diags.is_empty(), "{diags:?}");
        assert_eq!(subjects_of(&model, "money/tests-of-an-amount-count-cents"), ["cart/refund", "cart/total/with-a-coupon", "cart/total/with-shipping"]);
        let cart = &model.components["cart"];
        let refund = cart.rules.iter().find(|r| r.id == "refund").unwrap();
        let applying: Vec<String> = applying_to(&model, cart, refund).into_iter().map(|(c, r)| format!("{}/{}", c.id, r.id)).collect();
        assert_eq!(applying, ["money/tests-of-an-amount-count-cents"]);
        let pay = cart.rules.iter().find(|r| r.id == "pay").unwrap();
        assert!(applying_to(&model, cart, pay).is_empty());
        // The subjects come from the specs alone: no file is read to compute them.
        assert!(model.components.values().all(|c| c.files.iter().all(|f| f.ends_with(".feature") || f.ends_with(".toml") || f.ends_with(".md"))));
    }

    // spec: language/authors-can-write-a-convention-once-for-every-rule-that-rests-on-a-decision/declare-a-convention [unit]
    #[test]
    fn applies_to_names_one_decision_of_its_component_or_of_one_it_depends_on() {
        let cart = "@unit\nFeature: Cart\n\n  Scenario: Refund\n    Rests on: money/amounts-in-cents\n    When the buyer asks for a refund\n    Then the whole amount is paid back\n";
        let base = [("money/adr/amounts-in-cents.md", ADR), ("cart/cart.feature", cart), ("cart/cart.toml", "depends = [\"money\"]\n")];
        let with = |money: &str| -> Vec<String> {
            let mut files = base.to_vec();
            files.push(("money/money.feature", money));
            analyze(&files).1
        };
        assert!(with(MONEY).is_empty(), "{:?}", with(MONEY));
        let (model, _) = analyze(&[("money/money.feature", MONEY), base[0], base[1], base[2]]);
        let rule = &model.components["money"].rules[0];
        assert_eq!(rule.applies_to.as_ref().map(|l| l.path.as_str()), Some("money/amounts-in-cents"));
        // A decision that does not exist, and two of them, are P096.
        assert_eq!(with(&MONEY.replace("Applies to: amounts-in-cents", "Applies to: nope")), ["P096@money/money.feature:5: `applies to money/nope` names no decision"]);
        let two = MONEY.replace("Applies to: amounts-in-cents", "Applies to: amounts-in-cents\n    Applies to: other");
        assert_eq!(with(&two), ["P096@money/money.feature:5: a convention applies to one decision: write one `Applies to:` line"]);
        // Another component's decision needs `depends` (P091), as for `Rests on`.
        let elsewhere = "@lint\nFeature: Style\n\n  Scenario: Amounts are written in cents\n    Applies to: money/amounts-in-cents\n    When a test proves an amount\n    Then it writes it as whole cents\n";
        let mut files = base.to_vec();
        files.push(("money/money.feature", MONEY));
        files.push(("style/style.feature", elsewhere));
        let got = analyze(&files).1;
        assert_eq!(got, ["P091@style/style.feature:5: `money/amounts-in-cents` belongs to `money`: add `money` to `depends` in the component's TOML file (style)"]);
        files.push(("style/style.toml", "depends = [\"money\"]\n"));
        assert!(analyze(&files).1.is_empty());
    }

    // spec: verification/a-convention-is-checked-on-every-rule-that-follows-it/a-convention-without-subjects-cannot-pass [unit]
    #[test]
    fn a_convention_no_rule_rests_on_is_a_warning_that_names_the_decision() {
        let (_, diags) = analyze(&[("money/money.feature", MONEY), ("money/adr/amounts-in-cents.md", ADR)]);
        assert_eq!(diags, ["W117@money/money.feature:5: convention `tests-of-an-amount-count-cents` applies to `money/amounts-in-cents`, and no rule rests on it: it has nothing to check and cannot pass"]);
    }
}
