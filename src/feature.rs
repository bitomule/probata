// implements: language
//! `.feature` files: Gherkin read into the model.
//!
//! - The `Feature` is the component, and its id is the slug of its title.
//! - A `Scenario`, `Example` or `Scenario Outline` is a rule, and its id is the slug of its title.
//! - A `Rule` groups the scenarios under it, as a parent rule does. Its `Background` is the
//!   parent's `given`. Its own contract, when it has one, is `When:` and `Then:` lines in its
//!   description, since Gherkin gives a `Rule` no steps.
//! - `Given` steps are `given`, in order, a data table after the step it belongs to. `When` and
//!   `Then` steps are `when` and `then`: a text for one step, a list for several.
//! - A tag that names an extension or a runner says what runs the rule's tests; `@agent`, `@person`,
//!   `@capture` and `@video` ask for a judgment and `@manual` for a reminder. Tags are inherited from
//!   the `Feature` and the `Rule` as Gherkin does; the others (`@wip`) are not Probata's.
//! - An `Examples` table is `examples`.
//! - Lines of a description written `Key: value` carry what Gherkin has no syntax for: `Rests on`,
//!   `Applies to`, `Criteria`, `Crosses`, `Assets` and `Evidence`, each line one item of the list. Any other
//!   line of a description is prose.
//!
//! Gherkin tags and keywords come in the language the file's `# language:` line names; the keys of
//! a description are always English.

use gherkin::{Feature, GherkinEnv, Scenario, Step, StepType};

use crate::diag::Pos;
use crate::model::{Builder, Component, Loc, is_kebab};
use crate::rules::{PValue, Prop, slug};

/// The keys a scenario's description may carry.
const SCENARIO_KEYS: [&str; 6] = ["rests on", "applies to", "criteria", "crosses", "assets", "evidence"];

/// A `Rule`'s description may also carry the contract of the parent itself.
const RULE_KEYS: [&str; 8] = ["rests on", "applies to", "criteria", "crosses", "assets", "evidence", "when", "then"];

fn pos(line: usize) -> Pos {
    Pos { line: line as u32, col: 1 }
}

/// A table as the text a rule keeps: one `| a | b |` row per line.
fn table_text(rows: &[Vec<String>]) -> String {
    rows.iter().map(|row| format!("| {} |", row.join(" | "))).collect::<Vec<_>>().join("\n")
}

/// The values of the tags written `@key:value`, in order, each once.
fn tag_values(tags: &[&Vec<String>], key: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for tag in tags.iter().flat_map(|t| t.iter()) {
        let value = tag.trim_start_matches('@').strip_prefix(key).and_then(|v| v.strip_prefix(':'));
        if let Some(v) = value.filter(|v| !v.is_empty() && !out.iter().any(|o| o == v)) {
            out.push(v.to_string());
        }
    }
    out
}

/// The edit distance between two short words.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut last = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let next = row[j + 1];
            row[j + 1] = (last + usize::from(ca != *cb)).min(row[j] + 1).min(row[j + 1] + 1);
            last = next;
        }
    }
    row[b.len()]
}

/// An id a tag gives: lowercase letters, digits, dots and hyphens.
fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '-')) && !id.starts_with(['.', '-'])
}

/// A parent rule as written: a `Rule`, or a feature that is one rule of a component.
struct Node<'a> {
    id: String,
    name: &'a str,
    tags: &'a Vec<String>,
    line: usize,
    background: &'a Option<gherkin::Background>,
    description: &'a Option<String>,
    scenarios: &'a [Scenario],
    rules: &'a [gherkin::Rule],
}

struct Reader<'a, 'b> {
    b: &'a mut Builder<'b>,
    lines: Vec<&'a str>,
    /// The id of the component being read.
    component: String,
}

/// Reads one `.feature` file into the model.
/// The id of the component the feature is, when it is one.
pub fn read(b: &mut Builder, src: &str) -> Option<String> {
    let feature = match Feature::parse(src, GherkinEnv::default()) {
        Ok(f) => f,
        Err(e) => {
            // `Error at <line>:<column>: <what was expected>`
            let message = e.to_string();
            let line = message.strip_prefix("Error at ").and_then(|m| m.split(':').next()).and_then(|l| l.parse().ok()).unwrap_or(1);
            let shown = if message.contains("fatal error") {
                "Gherkin stopped at a fatal error, usually a `# language:` line that names a language it does not know"
            } else {
                "this is not where Gherkin expects a keyword, a step, a tag, a table or a description"
            };
            b.err(Pos { line, col: 1 }, "G001", format!("not a Gherkin file: {shown}"));
            return None;
        }
    };
    let line = feature.position.line;
    let spec = tag_values(&[&feature.tags], "spec").into_iter().next();
    let (id, parent_id) = match &spec {
        Some(spec) => match spec.split_once('.') {
            Some((component, name)) if valid_id(name) => (component.to_string(), Some(name.to_string())),
            _ => {
                b.err(pos(line), "G015", "`@spec:` is `@spec:<component>.<name>`: the component, a dot and the id of the rule this feature is");
                return None;
            }
        },
        None => (slug(&feature.name), None),
    };
    if id.is_empty() {
        b.err(pos(line), "G002", "a feature needs a title with letters or digits: its component id is the title's slug");
        return None;
    }
    if !is_kebab(&id) {
        b.err(pos(line), "P011", format!("`{id}`, the component of the feature, is not a valid component name: use kebab-case starting with a letter"));
    }
    let mut comp = b.open_component(&id, line as u32);
    let mut r = Reader { b, lines: src.lines().collect(), component: id.clone() };
    if spec.is_none() {
        let written: Vec<usize> = r.located(&feature.description, line).into_iter().map(|(_, at)| at).collect();
        if let Some(description) = r.prose(&written) {
            comp.description = Some(match comp.description.take() {
                Some(earlier) => format!("{earlier}\n\n{description}"),
                None => description,
            });
        }
    }
    r.lint_tags(&feature.tags, line);
    match parent_id {
        // `@spec:<component>.<name>`: the feature is one rule of the component, its scenarios and
        // its `Rule`s the rules under it. Its background is that rule's `given`.
        Some(parent_id) => {
            let node = Node { id: parent_id, name: &feature.name, tags: &feature.tags, line, background: &feature.background, description: &feature.description, scenarios: &feature.scenarios, rules: &feature.rules };
            r.node(&mut comp, None, &[], node);
        }
        None => {
            if let Some(background) = &feature.background {
                let message = "a feature's background has no rule to belong to: put it in a `Rule`, whose background is the `given` of the parent rule";
                r.b.err(pos(background.position.line), "G004", message);
            }
            for sc in &feature.scenarios {
                r.scenario(&mut comp, None, &[&feature.tags], sc);
            }
            for rule in &feature.rules {
                r.rule(&mut comp, None, &feature.tags, rule);
            }
        }
    }
    r.b.close_component(comp);
    Some(id)
}

impl Reader<'_, '_> {
    /// A tag that says nothing of how a rule is proved but is one typo away from one that does.
    fn lint_tags(&mut self, tags: &[String], line: usize) {
        for tag in tags {
            let name = tag.trim_start_matches('@');
            if name.contains(':') || name.len() < 3 || self.b.model.proves(name) {
                continue;
            }
            let near = self.b.model.ways().into_iter().find(|m| distance(name, m) <= 2 && distance(name, m) * 2 <= name.len().max(m.len())).map(str::to_string);
            if let Some(way) = near {
                let at = (0..line.saturating_sub(1)).rev().find(|i| self.lines[*i].split_whitespace().any(|w| w.trim_start_matches('@') == name)).map_or(line, |i| i + 1);
                self.b.warn(pos(at), "W115", format!("tag `@{name}` says nothing of how the rule is proved, and `@{way}` does: a typo? any other tag is not Probata's"));
            }
        }
    }

    /// The id a scenario or a rule gives itself with `@id:<id>`, and the title's slug otherwise.
    fn id_of(&mut self, tags: &[String], line: usize) -> Option<String> {
        let id = tag_values(&[&tags.to_vec()], "id").into_iter().next()?;
        if !valid_id(&id) {
            self.b.err(pos(line), "G016", format!("`@id:{id}`: an id is lowercase letters, digits, dots and hyphens"));
            return None;
        }
        Some(id)
    }

    /// How the tags say a rule is proved, the first time each appears: what runs its tests, and its
    /// `verify`, the judgments and the reminder.
    fn proofs(&self, tags: &[&Vec<String>]) -> (Vec<String>, Vec<String>) {
        let model = &self.b.model;
        self.named(tags).into_iter().partition(|name| !model.before && model.methods.contains_key(name))
    }

    fn named(&self, tags: &[&Vec<String>]) -> Vec<String> {
        let mut out: Vec<String> = vec![];
        for tag in tags.iter().flat_map(|t| t.iter()) {
            let name = tag.trim_start_matches('@');
            if self.b.model.proves(name) && !out.iter().any(|m| m == name) {
                out.push(name.to_string());
            }
        }
        out
    }

    /// The `Key: value` lines of a description: the key, the value and the line of the file, for
    /// the keys `allowed` names; and the prose, every other line.
    fn keys(&mut self, description: &Option<String>, from: usize, allowed: &[&str]) -> (Vec<(String, String, usize)>, Option<String>) {
        let mut out = vec![];
        let mut said = vec![];
        for (text, line) in self.located(description, from) {
            let Some((key, value)) = text.split_once(':') else {
                said.push(line);
                continue;
            };
            let key = key.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
            if !allowed.contains(&key.as_str()) {
                let near = allowed.iter().find(|k| distance(&key, k) <= 2 && distance(&key, k) * 2 <= key.len().max(k.len()));
                if let (Some(known), false) = (near, text.starts_with(' ')) {
                    self.b.warn(pos(line), "W116", format!("`{}:` is not a key of a description, and `{known}:` is: a typo? any other line is prose", text.split(':').next().unwrap_or_default().trim()));
                }
                said.push(line);
                continue;
            }
            if value.trim().is_empty() {
                self.b.err(pos(line), "G009", format!("`{}:` needs a value on the same line", key));
                continue;
            }
            out.push((key, value.trim().to_string(), line));
        }
        (out, self.prose(&said))
    }

    /// Each line of a description under the title at line `from`, with its line in the file.
    fn located<'d>(&self, description: &'d Option<String>, from: usize) -> Vec<(&'d str, usize)> {
        let mut at = from;
        description.iter().flat_map(|d| d.lines()).map(|text| {
            let line = (at..self.lines.len()).find(|i| self.lines[*i].trim() == text.trim()).map_or(from, |i| i + 1);
            at = line;
            (text, line)
        }).collect()
    }

    /// The prose lines of a description as one text. Gherkin drops blank lines, so where the file
    /// has them between two lines of prose they are read from it.
    fn prose(&self, lines: &[usize]) -> Option<String> {
        let mut out: Vec<&str> = vec![];
        let mut last = None;
        for &line in lines {
            if last.is_some_and(|last| self.lines.get(last..line - 1).is_some_and(|between| between.iter().any(|l| l.trim().is_empty()))) {
                out.push("");
            }
            out.push(self.lines[line - 1].trim());
            last = Some(line);
        }
        let text = out.join("\n");
        (!text.trim().is_empty()).then(|| text.trim().to_string())
    }

    /// The steps of a section, in order: the `given` items, and the `when` and `then` texts.
    fn steps(&mut self, steps: &[Step]) -> (Vec<PValue>, Vec<String>, Vec<String>, u32, u32, u32) {
        let (mut given, mut when, mut then) = (vec![], vec![], vec![]);
        let (mut line_given, mut line_when, mut line_then) = (0, 0, 0);
        let mut phase = StepType::Given;
        let rank = |t: StepType| match t {
            StepType::Given => 0,
            StepType::When => 1,
            StepType::Then => 2,
        };
        for step in steps {
            let line = step.position.line;
            if rank(step.ty) < rank(phase) {
                self.b.err(pos(line), "G003", "steps go `Given`, then `When`, then `Then`: a rule is a context, an action and its outcome");
                continue;
            }
            phase = step.ty;
            if step.docstring.is_some() {
                self.b.err(pos(line), "G005", "a doc string is not read: a step is a text and, for `Given`, a data table");
                continue;
            }
            let table = step.table.as_ref().map(|t| &t.rows);
            if let Some(rows) = table {
                if step.ty != StepType::Given {
                    self.b.err(pos(line), "G006", "only a `Given` step carries a data table");
                    continue;
                }
                if rows.iter().flatten().any(|cell| cell.contains('|') || cell.contains('\n')) {
                    self.b.err(pos(line), "G006", "a table cell cannot hold `|` or a line break");
                    continue;
                }
            }
            match step.ty {
                StepType::Given => {
                    if line_given == 0 {
                        line_given = line as u32;
                    }
                    given.push(PValue::Text(step.value.clone()));
                    if let Some(rows) = table {
                        given.push(PValue::Text(table_text(rows)));
                    }
                }
                StepType::When => {
                    if line_when == 0 {
                        line_when = line as u32;
                    }
                    when.push(step.value.clone());
                }
                StepType::Then => {
                    if line_then == 0 {
                        line_then = line as u32;
                    }
                    then.push(step.value.clone());
                }
            }
        }
        (given, when, then, line_given, line_when, line_then)
    }

    /// A `Rule` of a feature that is a component: a parent rule, with its scenarios under it.
    fn rule(&mut self, comp: &mut Component, outer: Option<&str>, inherited: &[String], rule: &gherkin::Rule) {
        let line = rule.position.line;
        self.lint_tags(&rule.tags, line);
        let id = match self.id_of(&rule.tags, line) {
            Some(id) => id,
            None => slug(&rule.name),
        };
        if id.is_empty() {
            return self.b.err(pos(line), "G013", format!("rule \"{}\" needs a title with letters or digits: its id is the title's slug", rule.name));
        }
        let node = Node { id, name: &rule.name, tags: &rule.tags, line, background: &rule.background, description: &rule.description, scenarios: &rule.scenarios, rules: &[] };
        self.node(comp, outer, inherited, node);
    }

    /// A parent rule and the rules under it: a `Rule`, or a feature that is one rule of a component.
    /// A feature's `Rule`s are parents too, one level below it.
    fn node(&mut self, comp: &mut Component, outer: Option<&str>, inherited: &[String], n: Node) {
        let line = n.line;
        let mut props: Vec<Prop> = vec![];
        if let Some(background) = n.background {
            let (given, when, then, line_given, ..) = self.steps(&background.steps);
            if !when.is_empty() || !then.is_empty() {
                self.b.err(pos(background.position.line), "G008", "a background holds `Given` steps only: they are the `given` of the parent rule");
            }
            if !given.is_empty() {
                props.push(Prop { name: "given".into(), value: PValue::List(given), line: line_given });
            }
        }
        let (mut keys, description) = self.keys(n.description, line, &RULE_KEYS);
        let contract = keys.iter().any(|(k, ..)| k == "when" || k == "then");
        let tags_of = [&inherited.to_vec(), n.tags];
        if contract {
            let decisions = tag_values(&tags_of, "decision");
            keys.splice(0..0, decisions.into_iter().map(|d| ("rests on".to_string(), d, line)));
        }
        let (own, rest): (Vec<_>, Vec<_>) = keys.into_iter().partition(|(k, ..)| k == "when" || k == "then");
        for key in ["when", "then"] {
            if let Some(prop) = grouped(&own, key, true) {
                props.push(prop);
            }
        }
        let (tagged, verify) = self.proofs(&tags_of);
        if contract && (self.b.model.before || !verify.is_empty()) {
            props.push(Prop { name: "verify".into(), line: line as u32, value: PValue::List(verify.into_iter().map(PValue::Name).collect()) });
        }
        props.extend(list_props(&rest));
        let full = match outer {
            Some(outer) => format!("{outer}/{}", n.id),
            None => n.id.clone(),
        };
        let loc = Loc { file: self.b.file.clone(), line: line as u32 };
        let has_children = !n.scenarios.is_empty() || !n.rules.is_empty();
        let mut parent = self.b.rule(&self.component, full.clone(), n.name.to_string(), props, has_children, loc);
        parent.tagged = tagged;
        parent.parent = outer.map(|o| format!("{}/{o}", comp.id));
        parent.description = description;
        comp.rules.push(parent);
        let inherited_tags: Vec<String> = inherited.iter().chain(n.tags.iter()).cloned().collect();
        for sc in n.scenarios {
            self.scenario(comp, Some(&full), &[&inherited_tags], sc);
        }
        for rule in n.rules {
            self.rule(comp, Some(&full), &inherited_tags, rule);
        }
    }

    fn scenario(&mut self, comp: &mut Component, parent: Option<&str>, inherited: &[&Vec<String>], sc: &Scenario) {
        let line = sc.position.line;
        self.lint_tags(&sc.tags, line);
        let slugged = match self.id_of(&sc.tags, line) {
            Some(id) => id,
            None => slug(&sc.name),
        };
        if slugged.is_empty() {
            return self.b.err(pos(line), "G013", format!("rule \"{}\" needs a title with letters or digits: its id is the title's slug", sc.name));
        }
        let (given, when, then, line_given, line_when, line_then) = self.steps(&sc.steps);
        let mut props: Vec<Prop> = vec![];
        if !given.is_empty() {
            props.push(Prop { name: "given".into(), value: PValue::List(given), line: line_given });
        }
        for (name, steps, at) in [("when", when, line_when), ("then", then, line_then)] {
            match steps.len() {
                0 => {}
                1 => props.push(Prop { name: name.into(), value: PValue::Text(steps[0].clone()), line: at }),
                _ => props.push(Prop { name: name.into(), value: PValue::List(steps.into_iter().map(PValue::Text).collect()), line: at }),
            }
        }
        let mut tags: Vec<&Vec<String>> = inherited.to_vec();
        tags.push(&sc.tags);
        let (tagged, verify) = self.proofs(&tags);
        if !verify.is_empty() {
            props.push(Prop { name: "verify".into(), value: PValue::List(verify.into_iter().map(PValue::Name).collect()), line: line as u32 });
        }
        if sc.examples.len() > 1 {
            self.b.err(pos(sc.examples[1].position.line), "G007", "a rule has one `Examples` table");
        }
        if let Some(examples) = sc.examples.first() {
            match &examples.table {
                Some(table) if !table.rows.iter().flatten().any(|c| c.contains('|') || c.contains('\n')) => {
                    props.push(Prop { name: "examples".into(), value: PValue::Text(table_text(&table.rows)), line: examples.position.line as u32 });
                }
                Some(_) => self.b.err(pos(examples.position.line), "G006", "a table cell cannot hold `|` or a line break"),
                None => self.b.err(pos(examples.position.line), "G006", "`Examples` needs a table: a header row and at least one more"),
            }
        }
        let mut keys: Vec<(String, String, usize)> = tag_values(&tags, "decision").into_iter().map(|d| ("rests on".to_string(), d, line)).collect();
        let (written, description) = self.keys(&sc.description, line, &SCENARIO_KEYS);
        keys.extend(written);
        props.extend(list_props(&keys));
        let mut id = slugged;
        let mut parent_ref = None;
        if let Some(parent) = parent {
            id = format!("{parent}/{id}");
            parent_ref = Some(format!("{}/{parent}", comp.id));
        }
        let loc = Loc { file: self.b.file.clone(), line: line as u32 };
        let mut rule = self.b.rule(&self.component, id, sc.name.clone(), props, false, loc);
        rule.tagged = tagged;
        rule.parent = parent_ref;
        rule.description = description;
        comp.rules.push(rule);
    }
}

/// The lines of one key as one property: a text for one line, a list of texts for several.
fn grouped(entries: &[(String, String, usize)], key: &str, one_is_text: bool) -> Option<Prop> {
    let mine: Vec<&(String, String, usize)> = entries.iter().filter(|(k, ..)| k == key).collect();
    let first = mine.first()?;
    let items: Vec<PValue> = mine.iter().map(|(_, v, _)| PValue::Text(v.clone())).collect();
    let value = if one_is_text && items.len() == 1 { items.into_iter().next()? } else { PValue::List(items) };
    Some(Prop { name: key.to_string(), value, line: first.2 as u32 })
}

/// The lines of each key as a list property, in the order the keys first appear.
fn list_props(entries: &[(String, String, usize)]) -> Vec<Prop> {
    let mut order: Vec<&str> = vec![];
    for (key, ..) in entries {
        if !order.contains(&key.as_str()) {
            order.push(key);
        }
    }
    order.into_iter().filter_map(|key| grouped(entries, key, false)).collect()
}

#[cfg(test)]
mod tests {
    use crate::model::Model;

    fn read_all(texts: &[(&str, &str)]) -> (Model, Vec<String>) {
        let sources: Vec<(String, String)> = texts.iter().map(|(n, t)| (n.to_string(), t.to_string())).collect();
        let (model, diags) = crate::analyze(&sources);
        (model, diags.iter().map(|d| format!("{}@{}:{}", d.code, d.file, d.pos.line)).collect())
    }

    const METHODS: (&str, &str) = ("probata.toml", "[runner.unit]\n\n[runner.cli]\n");

    fn rules(model: &Model, component: &str) -> Vec<String> {
        model.components[component].rules.iter().map(|r| r.id.clone()).collect()
    }

    // spec: language/a-feature-file-is-a-component-and-its-scenarios-are-rules
    #[test]
    fn a_feature_is_a_component_and_its_scenarios_are_rules() {
        let feature = "@unit\nFeature: Shipping price\n  Prose about the feature.\n\n  Scenario: Heavy parcels\n    Given a basket\n    When the parcel weighs more than 30 kg\n    Then shipping costs 12 €\n";
        let (model, diags) = read_all(&[METHODS, ("shipping.feature", feature)]);
        assert!(diags.is_empty(), "{diags:?}");
        let rule = &model.components["shipping-price"].rules[0];
        assert_eq!((rule.id.as_str(), rule.title.as_str(), rule.loc.line), ("heavy-parcels", "Heavy parcels", 5));
        let props: Vec<(&str, serde_json::Value)> = rule.props.iter().map(|p| (p.name.as_str(), p.value.to_json())).collect();
        assert_eq!(props, [
            ("given", serde_json::json!(["a basket"])),
            ("when", serde_json::json!("the parcel weighs more than 30 kg")),
            ("then", serde_json::json!("shipping costs 12 €")),
        ]);
        assert_eq!(rule.runner.as_deref(), Some("unit"));
    }

    // spec: language/a-feature-file-is-a-component-and-its-scenarios-are-rules
    #[test]
    fn a_rule_groups_its_scenarios_and_its_background_is_the_given_of_the_parent() {
        let feature = "Feature: Cart\n\n  Rule: Totals\n    Background:\n      Given a cart\n      And a coupon\n\n    @unit\n    Scenario: One item\n      When one item is added\n      Then the total is its price\n\n    @cli\n    Scenario: Two items\n      When two items are added\n      Then the total is the sum\n";
        let (model, diags) = read_all(&[METHODS, ("cart.feature", feature)]);
        assert!(diags.is_empty(), "{diags:?}");
        assert_eq!(rules(&model, "cart"), ["totals", "totals/one-item", "totals/two-items"]);
        let c = &model.components["cart"];
        assert!(c.rules[0].has_children);
        assert_eq!(c.rules[0].props.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["given"]);
        assert_eq!(c.rules[1].parent.as_deref(), Some("cart/totals"));
        let steps = crate::rules::background(c, &c.rules[1]);
        assert_eq!(steps, [serde_json::json!({ "text": "a cart" }), serde_json::json!({ "text": "a coupon" })]);
        let verify = |i: usize| c.rules[i].methods().unwrap().collect::<Vec<_>>();
        assert_eq!((verify(1), verify(2)), (vec!["unit"], vec!["cli"]));
    }

    // spec: language/tags-say-what-proves-a-rule
    #[test]
    fn tags_are_inherited_from_the_feature_and_the_rule_and_only_methods_count() {
        let feature = "@unit @wip\nFeature: Cart\n\n  @manual\n  Rule: Totals\n    @unit @agent\n    Scenario: One item\n      Criteria: it adds up\n      When one item is added\n      Then the total is its price\n";
        let (model, diags) = read_all(&[METHODS, ("cart.feature", feature)]);
        assert!(diags.is_empty(), "{diags:?}");
        let child = &model.components["cart"].rules[1];
        assert_eq!(child.methods().unwrap().collect::<Vec<_>>(), ["unit", "manual", "agent"]);
        assert_eq!(crate::rules::props_json(&child.props)["verify"], serde_json::json!(["manual", "agent"]), "what runs its tests is no part of what it means");
    }

    /// What proves the rule of a feature with `tags`, in a project with `runners`, or its errors.
    fn proved(runners: &[&str], tags: &str) -> Result<Vec<String>, Vec<String>> {
        let project: String = runners.iter().map(|r| format!("[runner.{r}]\n")).collect();
        let feature = format!("Feature: Cart\n\n  {tags}\n  Scenario: Pay\n    When a\n    Then b\n");
        let sources = [("probata.toml".to_string(), project), ("cart.feature".to_string(), feature)];
        let (model, diags) = crate::analyze(&sources);
        let wrong: Vec<String> = diags.into_iter().map(|d| format!("{} {}", d.code, d.message)).collect();
        if wrong.is_empty() { Ok(model.components["cart"].rules[0].methods().unwrap().map(str::to_string).collect()) } else { Err(wrong) }
    }

    // spec: language/tags-say-what-proves-a-rule
    #[test]
    fn an_untagged_rule_is_run_by_the_only_thing_that_runs_tests() {
        assert_eq!(proved(&["unit"], "@wip").unwrap(), ["unit"]);
        assert_eq!(proved(&[], "@wip").unwrap(), ["tests"], "with nothing installed the rule is valid and nothing runs it");
        assert_eq!(proved(&["unit", "cli"], "@cli").unwrap(), ["cli"]);
        assert_eq!(proved(&["unit", "cli"], "@manual").unwrap(), ["manual"], "a reminder alone needs no test");
        assert_eq!(proved(&["unit", "cli"], "@wip").unwrap_err(), ["P119 rule `pay` does not say what runs its tests, and the project has `cli`, `unit`: name one in a tag of the scenario or its feature"]);
        assert_eq!(proved(&["unit", "cli"], "@unit @cli").unwrap_err(), ["P119 rule `pay` has its tests run by `unit` and by `cli`: one runs them, so split it in two"]);
    }

    // spec: language/a-feature-file-is-a-component-and-its-scenarios-are-rules
    #[test]
    fn several_when_and_then_steps_are_a_list_and_one_is_a_text() {
        let feature = "Feature: Cart\n\n  @unit\n  Scenario: Many\n    Given a cart\n    When one item is added\n    And another is added\n    Then the total is the sum\n    But no coupon applies\n";
        let (model, diags) = read_all(&[METHODS, ("cart.feature", feature)]);
        assert!(diags.is_empty(), "{diags:?}");
        let props = crate::rules::props_json(&model.components["cart"].rules[0].props);
        assert_eq!(props["when"], serde_json::json!(["one item is added", "another is added"]));
        assert_eq!(props["then"], serde_json::json!(["the total is the sum", "no coupon applies"]));
    }

    // spec: language/a-feature-file-is-a-component-and-its-scenarios-are-rules
    #[test]
    fn data_tables_and_examples_are_tables() {
        let feature = "Feature: Shipping\n\n  @unit\n  Scenario Outline: Parcels\n    Given a basket\n      | item | kg |\n      | lamp | 31 |\n    When the parcel weighs <kg> kg\n    Then shipping costs <price>\n\n    Examples:\n      | kg | price |\n      | 31 | 12 €  |\n      | 5  | 4 €   |\n";
        let (model, diags) = read_all(&[METHODS, ("shipping.feature", feature)]);
        assert!(diags.is_empty(), "{diags:?}");
        let rule = &model.components["shipping"].rules[0];
        let props = crate::rules::props_json(&rule.props);
        assert_eq!(props["given"], serde_json::json!(["a basket", "| item | kg |\n| lamp | 31 |"]));
        assert_eq!(props["examples"], serde_json::json!("| kg | price |\n| 31 | 12 € |\n| 5 | 4 € |"));
        assert_eq!(crate::rules::examples(rule).unwrap()["columns"], serde_json::json!(["kg", "price"]));
    }

    // spec: language/a-description-carries-what-gherkin-has-no-syntax-for
    #[test]
    fn the_description_carries_what_gherkin_has_no_syntax_for() {
        let feature = "Feature: Refunds\n\n  @agent\n  Scenario: Refund\n    The seller pays it back.\n    Rests on: hold-payments\n    Criteria: The refund is paid once\n    Criteria: It is paid within 48 hours\n    Evidence: docs/captures/refund.png\n    Assets: src/refund.rs\n    Crosses: api/refund\n    Given an order\n    When the buyer asks\n    Then the refund is paid\n";
        let (model, _) = read_all(&[METHODS, ("refunds.feature", feature)]);
        let rule = &model.components["refunds"].rules[0];
        let props = crate::rules::props_json(&rule.props);
        assert_eq!(props["criteria"], serde_json::json!(["The refund is paid once", "It is paid within 48 hours"]));
        assert_eq!(props["rests on"], serde_json::json!(["hold-payments"]));
        assert_eq!(props["evidence"], serde_json::json!(["docs/captures/refund.png"]));
        assert_eq!(props["assets"], serde_json::json!(["src/refund.rs"]));
        assert_eq!(props["crosses"], serde_json::json!(["api/refund"]));
        assert_eq!(rule.rests_on[0].path, "refunds/hold-payments");
        assert_eq!(rule.props.iter().find(|p| p.name == "criteria").unwrap().line, 7);
    }

    // spec: language/a-description-carries-what-gherkin-has-no-syntax-for
    #[test]
    fn a_rule_may_carry_its_own_contract_in_its_description() {
        let feature = "Feature: Shipping\n\n  @unit\n  Rule: Price\n    When: a basket is checked out\n    Then: shipping is charged\n\n    Scenario: Free\n      When the basket is over 50 €\n      Then shipping is free\n";
        let (model, diags) = read_all(&[METHODS, ("shipping.feature", feature)]);
        assert!(diags.is_empty(), "{diags:?}");
        let c = &model.components["shipping"];
        let parent = crate::rules::props_json(&c.rules[0].props);
        assert_eq!(parent, serde_json::json!({ "when": "a basket is checked out", "then": "shipping is charged" }));
        assert!(c.rules[0].has_children);
    }

    // spec: language/a-feature-that-says-what-gherkin-cannot-is-reported-with-its-line
    #[test]
    fn what_a_rule_cannot_say_is_reported_with_its_line() {
        let feature = "Feature: Cart\n\n  Background:\n    Given a cart\n\n  @unit\n  Scenario: Odd\n    When a\n    Then b\n    Given c\n\n  @unit\n  Scenario: Docs\n    Given a doc\n      \"\"\"\n      text\n      \"\"\"\n    When a\n    Then b\n\n  @unit\n  Scenario: Wrong table\n    When a\n      | x |\n    Then b\n";
        let (_, diags) = read_all(&[METHODS, ("cart.feature", feature)]);
        assert_eq!(diags, ["G004@cart.feature:3", "G003@cart.feature:10", "G005@cart.feature:14", "G006@cart.feature:23", "P113@cart.feature:22"]);
    }

    // spec: language/a-feature-that-says-what-gherkin-cannot-is-reported-with-its-line
    #[test]
    fn a_file_that_is_not_gherkin_is_reported() {
        let (_, diags) = read_all(&[("x.feature", "Not Gherkin at all\n")]);
        assert_eq!(diags.len(), 1, "{diags:?}");
        assert!(diags[0].starts_with("G001@x.feature:"), "{diags:?}");
    }

    // spec: language/tags-say-what-proves-a-rule
    #[test]
    fn a_scenario_that_does_not_say_which_of_two_runs_its_tests_is_an_error() {
        let feature = "Feature: Cart\n\n  @wip\n  Scenario: Untested\n    When a\n    Then b\n";
        let (_, diags) = read_all(&[METHODS, ("cart.feature", feature)]);
        assert_eq!(diags, ["P119@cart.feature:4"]);
    }

    // spec: language/a-feature-file-is-a-component-and-its-scenarios-are-rules
    #[test]
    fn the_keywords_come_in_the_language_of_the_file() {
        let feature = "# language: es\n@unit\nCaracterística: Carrito\n\n  Regla: Totales\n    Escenario: Uno\n      Dado un carrito\n      Cuando se añade un artículo\n      Entonces el total es su precio\n";
        let (model, diags) = read_all(&[METHODS, ("carrito.feature", feature)]);
        assert!(diags.is_empty(), "{diags:?}");
        assert_eq!(rules(&model, "carrito"), ["totales", "totales/uno"]);
    }

    // spec: language/a-feature-can-be-one-rule-of-a-component-and-name-its-rules
    #[test]
    fn a_spec_tag_makes_the_feature_one_rule_of_a_component_and_id_tags_keep_ids_through_a_retitle() {
        let feature = "@spec:billing.partial\n@decision:refund-what-is-left\nFeature: Partial refunds\n  Prose.\n\n  Background:\n    Given a paid order of 30 EUR\n\n  @id:more-than-left @unit\n  Scenario: More than what is left\n    When 20 EUR are refunded\n    Then the refund is refused\n\n  @id:up-to-left @cli\n  Scenario: Up to what is left\n    When 12 EUR are refunded\n    Then the refund is paid\n";
        let (model, diags) = read_all(&[METHODS, ("specs/billing/partial.feature", feature)]);
        assert_eq!(diags, ["P096@specs/billing/partial.feature:10", "P096@specs/billing/partial.feature:15"], "{diags:?}");
        assert_eq!(rules(&model, "billing"), ["partial", "partial/more-than-left", "partial/up-to-left"]);
        let c = &model.components["billing"];
        assert!(c.rules[0].has_children);
        assert_eq!(crate::rules::props_json(&c.rules[0].props), serde_json::json!({ "given": ["a paid order of 30 EUR"] }));
        assert_eq!(c.rules[1].parent.as_deref(), Some("billing/partial"));
        assert_eq!(crate::rules::props_json(&c.rules[1].props)["rests on"], serde_json::json!(["refund-what-is-left"]));
        assert_eq!(c.rules[2].methods().unwrap().collect::<Vec<_>>(), ["cli"]);
        // Retitled, the rule keeps its id and so its fingerprint and its ledger.
        let retitled = feature.replace("More than what is left", "Refusing more than is left");
        let (again, _) = read_all(&[METHODS, ("specs/billing/partial.feature", &retitled)]);
        assert_eq!(rules(&again, "billing"), rules(&model, "billing"));
    }

    // spec: language/a-feature-can-be-one-rule-of-a-component-and-name-its-rules
    #[test]
    fn a_spec_feature_holds_rules_a_level_down_and_a_bad_id_or_spec_is_reported() {
        let feature = "@spec:billing.a\n@unit\nFeature: A\n  When: a thing happens\n  Then: a thing follows\n\n  @id:one\n  Scenario: One\n    When a\n    Then b\n\n  Rule: Inner\n    Background:\n      Given a context\n\n    Scenario: Two\n      When a\n      Then b\n";
        let (model, diags) = read_all(&[METHODS, ("a.feature", feature)]);
        assert!(diags.is_empty(), "{diags:?}");
        assert_eq!(rules(&model, "billing"), ["a", "a/one", "a/inner", "a/inner/two"]);
        let c = &model.components["billing"];
        assert_eq!(c.rules[3].parent.as_deref(), Some("billing/a/inner"));
        assert_eq!(crate::rules::props_json(&c.rules[0].props), serde_json::json!({ "when": "a thing happens", "then": "a thing follows" }));
        assert_eq!(crate::rules::background(c, &c.rules[3]), [serde_json::json!({ "text": "a context" })]);
        let (_, diags) = read_all(&[METHODS, ("a.feature", "@spec:billing\n@unit\nFeature: A\n")]);
        assert_eq!(diags, ["G015@a.feature:3"]);
        let (_, diags) = read_all(&[METHODS, ("a.feature", "@spec:billing.a\n@unit\nFeature: A\n\n  @id:Bad_Id\n  Scenario: One\n    When a\n    Then b\n")]);
        assert_eq!(diags, ["G016@a.feature:6"]);
    }

    // spec: language/a-typo-in-a-tag-or-a-key-is-a-warning
    #[test]
    fn a_tag_or_a_key_one_typo_from_a_known_one_is_warned_and_prose_is_not() {
        let feature = "@unti\nFeature: Cart\n\n  @unit @wip\n  Scenario: Pay\n    Rest on: x\n    Note: this is prose\n    The cart is paid: by card\n    When a\n    Then b\n";
        let (_, diags) = read_all(&[METHODS, ("cart.feature", feature)]);
        assert_eq!(diags, ["W115@cart.feature:1", "W116@cart.feature:6"]);
    }
}
