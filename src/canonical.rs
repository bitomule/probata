//! The text every fingerprint digests: JSON with the keys of each object sorted at every depth and
//! arrays in their order. A program can turn on serde_json's `preserve_order` through another
//! dependency; its objects then keep insertion order, and without this text its fingerprints
//! would differ from the command line's on the same ledger.

use serde_json::{Map, Value};

pub fn json(v: &Value) -> String {
    sorted(v).to_string()
}

fn sorted(v: &Value) -> Value {
    match v {
        Value::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            Value::Object(keys.into_iter().map(|k| (k.clone(), sorted(&m[k]))).collect::<Map<_, _>>())
        }
        Value::Array(a) => Value::Array(a.iter().map(sorted).collect()),
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use serde_json::json;

    use crate::verify::tests::repo;
    use crate::verify::{self, JudgeArgs};

    const SPEC: &str = "component billing {\n  owns \"src/\"\n}\n\nadr refunds {\n  title: \"Give the money back\"\n  body: \"Buyers trust a shop that refunds.\"\n}\n\nmethod unit;\nmethod review judged agent;\n\nrule \"Refund\" {\n  when: \"a buyer asks for a refund\"\n  then: \"it is paid within 48 hours\"\n  verify: [review]\n  criteria: [\"The refund is paid once\"]\n  rests on: [\"refunds\"]\n}\n\nmachine Order {\n  verify: [unit];\n  states placed*, paid;\n  pay: placed -> paid;\n}\n";

    /// The rule, decision, event and nested-object digests and the judgment fingerprint, as the
    /// build without `preserve_order` computes them.
    const GOLDEN: [&str; 5] = [
        "0ff6ce5d17d38b5488b5d09034eae100",
        "b0dd453a70f7d164f5454228579b740c",
        "b8379e9765332550866973da51b3b951",
        "3968619b662cb81de758b8463c56a8b8",
        "532ab25237412dca33fa8f1c645c6232",
    ];

    const LEDGER_PATH: &str = ".probata/ledger/billing/methods/refund/review.json";
    const LEDGER: &str = r#"{
  "format": 1,
  "entries": [
    {
      "fingerprint": "532ab25237412dca33fa8f1c645c6232",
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
          "role": "kind",
          "id": "judgment",
          "digest": ""
        },
        {
          "role": "meaning",
          "id": "rule",
          "digest": "b44f2eeed39937c93812178ca6e5022c"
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
        let mut files = vec![("specs/billing.probata", SPEC), ("src/refund.rs", source)];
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
        let args = JudgeArgs { reference: "billing/refund".into(), kind: "judgment".into(), verdict: "met".into(), reasoning: "r".into(), nearest_wrong: None, method: Some("review".into()), by: Some("agent".into()) };
        let path = ws.judge(&root, &args).unwrap();
        let written = (path.strip_prefix(&root).unwrap().display().to_string(), std::fs::read_to_string(&path).unwrap());
        let seen = (fingerprints(&root), written);
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(seen, (GOLDEN.map(String::from).to_vec(), (LEDGER_PATH.to_string(), LEDGER.to_string())));
    }

    // spec: ledger/every-program-that-links-probata-reads-the-same-ledger [unit]
    #[test]
    fn a_ledger_the_other_build_recorded_is_valid() {
        let root = project("canonical-shared", &[(LEDGER_PATH, LEDGER)]);
        let ws = crate::load(&[root.join("specs")], &root);
        let open: Vec<_> = ws.validate(&root, crate::Validation::List).unwrap().items.into_iter().filter(|i| i.subject == "billing/refund").map(|i| (i.state, i.changed)).collect();
        let _ = std::fs::remove_dir_all(&root);
        assert!(open.is_empty(), "{open:?}");
    }
}
