//! Treat the evidence pass as the oracle, including every byte of the wire snippet.
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Default)]
pub struct FindPasses {
    pub early: Vec<Value>,
    pub evidence: Vec<Value>,
    boundary: bool,
    total: Option<u64>,
}
impl FindPasses {
    pub fn frame(&mut self, kind: &str, payload: &Value) {
        if kind == "progress" && payload["pass"] == 1 {
            assert!(!self.boundary);
            self.boundary = true;
        } else if kind == "matches" {
            let pass = if self.boundary { &mut self.evidence } else { &mut self.early };
            pass.extend(payload["items"].as_array().unwrap().iter().cloned());
        } else if kind == "finished" {
            self.total = payload["hits"].as_u64();
        }
    }
    pub fn verify(&self) {
        assert!(self.boundary);
        assert_eq!(self.total, Some(self.evidence.len() as u64));
        let key = |v: &Value| serde_json::from_value::<Vec<u64>>(v["position"].clone()).unwrap();
        let mut union = BTreeMap::new();
        for m in &self.early {
            assert!(union.insert(key(m), m).is_none(), "repeated early match");
        }
        for m in &self.evidence {
            assert!(m.get("occurrence").is_none());
            if let Some(prior) = union.insert(key(m), m) {
                assert_eq!(prior, m);
            }
        }
        assert!(union.into_values().eq(self.evidence.iter()), "unsound or out-of-order matches");
    }
}
