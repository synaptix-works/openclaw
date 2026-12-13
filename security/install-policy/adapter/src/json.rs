// Strict JSON value with duplicate-key rejection and compact serialization.
use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use std::fmt;

#[derive(Debug, Clone, PartialEq)]
pub enum J {
    Null,
    Bool(bool),
    Num(serde_json::Number),
    Str(String),
    Arr(Vec<J>),
    Obj(Vec<(String, J)>),
}

impl J {
    pub fn get(&self, key: &str) -> Option<&J> {
        match self {
            J::Obj(pairs) => pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            J::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            J::Bool(b) => Some(*b),
            _ => None,
        }
    }
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            J::Num(n) => n.as_i64(),
            _ => None,
        }
    }
    pub fn is_obj(&self) -> bool {
        matches!(self, J::Obj(_))
    }
    pub fn to_compact(&self) -> Vec<u8> {
        let mut out = Vec::new();
        write_json(self, &mut out);
        out
    }
}

fn write_json(j: &J, out: &mut Vec<u8>) {
    match j {
        J::Null => out.extend_from_slice(b"null"),
        J::Bool(true) => out.extend_from_slice(b"true"),
        J::Bool(false) => out.extend_from_slice(b"false"),
        J::Num(n) => out.extend_from_slice(n.to_string().as_bytes()),
        J::Str(s) => {
            out.extend_from_slice(serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into()).as_bytes())
        }
        J::Arr(items) => {
            out.push(b'[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                write_json(item, out);
            }
            out.push(b']');
        }
        J::Obj(pairs) => {
            out.push(b'{');
            for (i, (k, v)) in pairs.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                out.extend_from_slice(serde_json::to_string(k).unwrap_or_else(|_| "\"\"".into()).as_bytes());
                out.push(b':');
                write_json(v, out);
            }
            out.push(b'}');
        }
    }
}

pub fn parse_strict(raw: &[u8]) -> Result<J, String> {
    serde_json::from_slice::<J>(raw).map_err(|e| format!("invalid JSON: {}", e))
}

struct JVisitor;

impl<'de> Deserialize<'de> for J {
    fn deserialize<D>(deserializer: D) -> Result<J, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(JVisitor)
    }
}

impl<'de> Visitor<'de> for JVisitor {
    type Value = J;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("any JSON value")
    }
    fn visit_bool<E>(self, v: bool) -> Result<J, E> where E: de::Error {
        Ok(J::Bool(v))
    }
    fn visit_i64<E>(self, v: i64) -> Result<J, E> where E: de::Error {
        Ok(J::Num(v.into()))
    }
    fn visit_u64<E>(self, v: u64) -> Result<J, E> where E: de::Error {
        Ok(J::Num(v.into()))
    }
    fn visit_f64<E>(self, v: f64) -> Result<J, E> where E: de::Error {
        match serde_json::Number::from_f64(v) {
            Some(n) => Ok(J::Num(n)),
            None => Err(de::Error::custom("non-finite number")),
        }
    }
    fn visit_str<E>(self, v: &str) -> Result<J, E> where E: de::Error {
        Ok(J::Str(v.to_string()))
    }
    fn visit_string<E>(self, v: String) -> Result<J, E> where E: de::Error {
        Ok(J::Str(v))
    }
    fn visit_none<E>(self) -> Result<J, E> where E: de::Error {
        Ok(J::Null)
    }
    fn visit_unit<E>(self) -> Result<J, E> where E: de::Error {
        Ok(J::Null)
    }
    fn visit_some<D>(self, d: D) -> Result<J, D::Error>
    where
        D: Deserializer<'de>,
    {
        Deserialize::deserialize(d)
    }
    fn visit_seq<A>(self, mut seq: A) -> Result<J, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let mut items = Vec::new();
        while let Some(item) = seq.next_element::<J>()? {
            items.push(item);
        }
        Ok(J::Arr(items))
    }
    fn visit_map<A>(self, mut map: A) -> Result<J, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut pairs: Vec<(String, J)> = Vec::new();
        while let Some((k, v)) = map.next_entry::<String, J>()? {
            if pairs.iter().any(|(ek, _)| *ek == k) {
                return Err(de::Error::custom("duplicate JSON key"));
            }
            pairs.push((k, v));
        }
        Ok(J::Obj(pairs))
    }
}
