//! Responsibilities: decode protobuf Struct and Value results for the existing tool-result part.
//! Not responsible for: indexing tool keys or values as authored conversation text.

use prost::{Message, Oneof};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, PartialEq, Message)]
pub(super) struct Object {
    #[prost(btree_map = "string,message", tag = "1")]
    fields: BTreeMap<String, NativeValue>,
}
impl Object {
    pub fn json(self) -> Value {
        Value::Object(self.fields.into_iter().map(|(k, v)| (k, v.json())).collect())
    }
}
#[derive(Clone, PartialEq, Message)]
pub(super) struct NativeValue {
    #[prost(oneof = "Kind", tags = "1,2,3,4,5,6")]
    kind: Option<Kind>,
}
#[derive(Clone, PartialEq, Oneof)]
enum Kind {
    #[prost(int32, tag = "1")]
    Null(i32),
    #[prost(double, tag = "2")]
    Number(f64),
    #[prost(string, tag = "3")]
    String(String),
    #[prost(bool, tag = "4")]
    Bool(bool),
    #[prost(message, tag = "5")]
    Object(Object),
    #[prost(message, tag = "6")]
    List(List),
}
#[derive(Clone, PartialEq, Message)]
struct List {
    #[prost(message, repeated, tag = "1")]
    values: Vec<NativeValue>,
}
impl NativeValue {
    pub fn json(self) -> Value {
        match self.kind {
            Some(Kind::Number(v)) => Value::from(v),
            Some(Kind::String(v)) => Value::from(v),
            Some(Kind::Bool(v)) => Value::from(v),
            Some(Kind::Object(v)) => v.json(),
            Some(Kind::List(v)) => Value::Array(v.values.into_iter().map(Self::json).collect()),
            _ => Value::Null,
        }
    }
}
