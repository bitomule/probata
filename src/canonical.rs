// implements: ledger
//! The text every fingerprint digests: JSON with the keys of each object sorted by their bytes at
//! every depth and arrays in their order. It is written here, not by `serde_json`'s object, so it
//! does not depend on the features of `serde_json` a program that links Probata turns on.

use serde_json::Value;

pub fn json(v: &Value) -> String {
    let mut out = String::new();
    write(v, &mut out);
    out
}

fn write(v: &Value, out: &mut String) {
    match v {
        Value::Object(m) => {
            let mut entries: Vec<(&String, &Value)> = m.iter().collect();
            entries.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
            out.push('{');
            for (i, (key, value)) in entries.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String(key.clone()).to_string());
                out.push(':');
                write(value, out);
            }
            out.push('}');
        }
        Value::Array(a) => {
            out.push('[');
            for (i, item) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write(item, out);
            }
            out.push(']');
        }
        scalar => out.push_str(&scalar.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use serde_json::json;

    // spec: ledger/every-program-that-links-probata-reads-the-same-ledger [unit]
    #[test]
    fn keys_are_written_in_byte_order_at_every_depth_whatever_order_they_were_added_in() {
        let mut inner = serde_json::Map::new();
        inner.insert("b".into(), json!(1));
        inner.insert("a".into(), json!([{"z": null, "y": "x\""}]));
        let mut outer = serde_json::Map::new();
        outer.insert("é".into(), json!(true));
        outer.insert("B".into(), serde_json::Value::Object(inner));
        assert_eq!(super::json(&serde_json::Value::Object(outer)), r#"{"B":{"a":[{"y":"x\"","z":null}],"b":1},"é":true}"#);
    }

    use crate::verify::tests::repo;
    use crate::verify::{self, JudgeArgs};

    const METHODS: &str = "[method.unit]\n\n[method.review]\njudged = \"agent\"\n";

    const FEATURE: &str = "Feature: Billing\n\n  @review\n  Scenario: Refund\n    Criteria: The refund is paid once\n    Rests on: refunds\n    When a buyer asks for a refund\n    Then it is paid within 48 hours\n";

    const MACHINE: &str = "[machine.Order]\nverify = [\"unit\"]\nstates = [\"placed*\", \"paid\"]\ntransitions = [{ event = \"pay\", from = \"placed\", to = \"paid\" }]\n";

    const ADR: &str = "---\ntitle: Give the money back\n---\nBuyers trust a shop that refunds.\n";

    /// The rule, decision, event and nested-object digests and the judgment fingerprint, as the
    /// build without `preserve_order` computes them.
    const GOLDEN: [&str; 5] = [
        "0ff6ce5d17d38b5488b5d09034eae100",
        "0fcc79dd1c8ffe1321931fcc93c65655",
        "b8379e9765332550866973da51b3b951",
        "3968619b662cb81de758b8463c56a8b8",
        "616358de91ffe488c19123a2e4224910",
    ];

    const LEDGER_PATH: &str = ".probata/ledger/billing/methods/refund/review.json";
    const LEDGER: &str = r#"{
  "format": 1,
  "entries": [
    {
      "fingerprint": "616358de91ffe488c19123a2e4224910",
      "verdict": "met",
      "evidence": []
    }
  ]
}
"#;

    /// The same entry as versions before 0.10 recorded it, with what it rests on.
    const LEDGER_WITH_INPUTS: &str = r#"{
  "format": 1,
  "entries": [
    {
      "fingerprint": "616358de91ffe488c19123a2e4224910",
      "verdict": "met",
      "evidence": [],
      "inputs": [
        {
          "role": "code",
          "id": "src/refund.rs",
          "digest": "e08dee1d36c1285db7199f18402ada86"
        },
        {
          "role": "criteria",
          "id": "rule",
          "digest": "a28e8e511c516f8d4b3399e11b11625f"
        },
        {
          "role": "meaning",
          "id": "rule",
          "digest": "912a1ee2bd7ff8c2182aa8ecb5c6ba25"
        },
        {
          "role": "method",
          "id": "review",
          "digest": "acac82d068cfb51b3e6329a315acdc1d"
        }
      ]
    }
  ]
}
"#;

    fn project(name: &str, extra: &[(&str, &str)]) -> PathBuf {
        let source = concat!("// ", "implements: billing/refund\nfn refund() -> u32 { 48 }\n");
        let mut files = vec![
            ("specs/probata.toml", METHODS),
            ("specs/billing/billing.feature", FEATURE),
            ("specs/billing/billing.toml", MACHINE),
            ("specs/billing/adr/refunds.md", ADR),
            ("src/refund.rs", source),
        ];
        files.extend_from_slice(extra);
        repo(name, &files)
    }

    fn fingerprints(root: &Path) -> Vec<String> {
        let ws = crate::load(&[root.join("specs")], root);
        let cx = verify::context(&ws.model, root).unwrap();
        let billing = &ws.model.components["billing"];
        let rule = verify::find_rule(&ws.model, "billing/refund").unwrap();
        let judgment = crate::methods::evaluate(&cx, billing, rule).unwrap().judgments.remove(0);
        vec![
            verify::rule_hash(rule),
            verify::decision_hash(crate::links::find_decision(&ws.model, "billing/refunds").unwrap()),
            verify::event_hash(&billing.machines[0], "pay"),
            crate::methods::digest(json!({"b": {"d": 1, "c": [{"y": 1, "x": 2}, "v"]}, "a": "z"})),
            judgment.fingerprint,
        ]
    }

    // spec: ledger/every-program-that-links-probata-reads-the-same-ledger [unit]
    #[test]
    fn fingerprints_and_ledger_bytes_are_the_same_in_every_build() {
        let root = project("canonical-golden", &[]);
        let ws = crate::load(&[root.join("specs")], &root);
        let args = JudgeArgs { reference: "billing/refund".into(), kind: "judgment".into(), verdict: "met".into(), reasoning: "r".into(), nearest_wrong: None, method: Some("review".into()), by: Some("agent".into()), on: None, model: None };
        let path = ws.judge(&root, &args).unwrap().address.unwrap();
        let written = (path.strip_prefix(&root).unwrap().display().to_string(), crate::ledger::read_text(&path).unwrap().unwrap());
        let seen = (fingerprints(&root), written);
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(seen, (GOLDEN.map(String::from).to_vec(), (LEDGER_PATH.to_string(), LEDGER.to_string())));
    }

    // spec: ledger/every-program-that-links-probata-reads-the-same-ledger [unit]
    #[test]
    fn a_ledger_the_other_build_recorded_is_valid() {
        let root = project("canonical-shared", &[(LEDGER_PATH, LEDGER_WITH_INPUTS)]);
        let ws = crate::load(&[root.join("specs")], &root);
        let open: Vec<_> = ws.validate(&root, crate::Validation::List).unwrap().items.into_iter().filter(|i| i.subject == "billing/refund").map(|i| (i.state, i.changed)).collect();
        let _ = std::fs::remove_dir_all(&root);
        assert!(open.is_empty(), "{open:?}");
    }
}
