//! LMXB documents as JSON, keeping attribute order:
//!
//! ```json
//! {"roots": [{"name": "movementset", "attrs": {"basewalkspeed": "5.6"}, "children": ["text"]}]}
//! ```
//!
//! An element is an object with `name` and optional `attrs` and `children`; a text node is a string.

use serde_json::{Map, Value};

use crate::{Document, Element, Error, Node, Result};

pub fn to_value(doc: &Document) -> Value {
    let mut m = Map::new();
    m.insert("roots".into(), Value::Array(doc.roots.iter().map(node_to_value).collect()));
    Value::Object(m)
}

pub fn node_to_value(n: &Node) -> Value {
    match n {
        Node::Text(t) => Value::String(t.clone()),
        Node::Element(e) => {
            let mut m = Map::new();
            m.insert("name".into(), Value::String(e.name.clone()));
            if !e.attrs.is_empty() {
                let a = e.attrs.iter().map(|(k, v)| (k.clone(), Value::String(v.clone()))).collect();
                m.insert("attrs".into(), Value::Object(a));
            }
            if !e.children.is_empty() {
                m.insert("children".into(), Value::Array(e.children.iter().map(node_to_value).collect()));
            }
            Value::Object(m)
        }
    }
}

pub fn to_string(doc: &Document) -> String {
    serde_json::to_string_pretty(&to_value(doc)).expect("JSON values always serialise")
}

fn bad(msg: impl Into<String>) -> Error {
    Error::Json(msg.into())
}

fn node_from_value(v: &Value) -> Result<Node> {
    match v {
        Value::String(s) => Ok(Node::Text(s.clone())),
        Value::Object(m) => {
            let name = m.get("name").and_then(Value::as_str).ok_or_else(|| bad("element without a \"name\" string"))?;
            let mut el = Element { name: name.to_owned(), ..Default::default() };
            if let Some(a) = m.get("attrs") {
                let a = a.as_object().ok_or_else(|| bad(format!("<{name}> \"attrs\" is not an object")))?;
                for (k, v) in a {
                    // Numbers and booleans are accepted for hand-written files.
                    let v = match v {
                        Value::String(s) => s.clone(),
                        Value::Number(n) => n.to_string(),
                        Value::Bool(b) => b.to_string(),
                        _ => return Err(bad(format!("<{name}> attribute {k:?} is not a string"))),
                    };
                    el.attrs.push((k.clone(), v));
                }
            }
            if let Some(c) = m.get("children") {
                let c = c.as_array().ok_or_else(|| bad(format!("<{name}> \"children\" is not an array")))?;
                el.children = c.iter().map(node_from_value).collect::<Result<_>>()?;
            }
            Ok(Node::Element(el))
        }
        _ => Err(bad("a node must be an object (element) or a string (text)")),
    }
}

pub fn from_value(v: &Value) -> Result<Document> {
    let roots = v
        .get("roots")
        .and_then(Value::as_array)
        .ok_or_else(|| bad("expected an object with a \"roots\" array"))?;
    Ok(Document { roots: roots.iter().map(node_from_value).collect::<Result<_>>()? })
}

pub fn from_str(s: &str) -> Result<Document> {
    from_value(&serde_json::from_str(s).map_err(|e| bad(e.to_string()))?)
}
