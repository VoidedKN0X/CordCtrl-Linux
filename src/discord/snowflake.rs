// SPDX-License-Identifier: GPL-3.0-only
//! Snowflakes: Discord's IDs, 64-bit numbers sent as strings, with their creation time inside.

use serde::{Deserialize, Deserializer, Serializer};

pub type Id = u64;

/// 2015-01-01T00:00:00Z, the first second of Discord time.
pub const EPOCH_MS: u64 = 1_420_070_400_000;

/// When the thing with this ID was made (Unix milliseconds).
pub fn time_ms(id: Id) -> u64 {
    (id >> 22) + EPOCH_MS
}

/// The smallest ID made at `ms` (for "messages after this time" and nonces).
pub fn from_time_ms(ms: u64) -> Id {
    ms.saturating_sub(EPOCH_MS) << 22
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// A message nonce as the web client makes it: a snowflake for "now".
pub fn nonce() -> String {
    from_time_ms(now_ms()).to_string()
}

/// Days since the Discord epoch (a read state's `last_viewed`).
pub fn days_since_epoch() -> u64 {
    now_ms().saturating_sub(EPOCH_MS) / 86_400_000
}

fn parse_value(v: &serde_json::Value) -> Option<Id> {
    match v {
        serde_json::Value::String(s) => s.parse().ok(),
        serde_json::Value::Number(n) => n.as_u64(),
        _ => None,
    }
}

/// An ID from JSON (a string or a number).
pub fn of(v: &serde_json::Value) -> Option<Id> {
    parse_value(v)
}

/// serde: an ID sent as a string (or number), written back as a string. Missing or null is 0.
pub mod id {
    use super::*;
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Id, D::Error> {
        let v = serde_json::Value::deserialize(d)?;
        Ok(parse_value(&v).unwrap_or(0))
    }
    pub fn serialize<S: Serializer>(v: &Id, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&v.to_string())
    }
}

/// serde: an optional ID.
pub mod opt_id {
    use super::*;
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Id>, D::Error> {
        let v = Option::<serde_json::Value>::deserialize(d)?;
        Ok(v.as_ref().and_then(parse_value))
    }
    pub fn serialize<S: Serializer>(v: &Option<Id>, s: S) -> Result<S::Ok, S::Error> {
        match v {
            Some(v) => s.serialize_str(&v.to_string()),
            None => s.serialize_none(),
        }
    }
}

/// serde: a list of IDs.
pub mod ids {
    use super::*;
    use serde::ser::SerializeSeq;
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Id>, D::Error> {
        let v = Option::<Vec<serde_json::Value>>::deserialize(d)?;
        Ok(v.unwrap_or_default().iter().filter_map(parse_value).collect())
    }
    pub fn serialize<S: Serializer>(v: &[Id], s: S) -> Result<S::Ok, S::Error> {
        let mut seq = s.serialize_seq(Some(v.len()))?;
        for i in v {
            seq.serialize_element(&i.to_string())?;
        }
        seq.end()
    }
}

/// serde: a permission bitfield sent as a decimal string.
pub mod bits {
    use super::*;
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
        let v = Option::<serde_json::Value>::deserialize(d)?;
        Ok(v.as_ref().and_then(parse_value).unwrap_or(0))
    }
    pub fn serialize<S: Serializer>(v: &u64, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&v.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_round_trip() {
        // The example from Discord's docs: 175928847299117063 was made 2016-04-30 11:18:25.796 UTC.
        assert_eq!(time_ms(175928847299117063), 1462015105796);
        let id = from_time_ms(1462015105796);
        assert_eq!(time_ms(id), 1462015105796);
        assert!(nonce().parse::<u64>().unwrap() > 175928847299117063);
    }

    #[test]
    fn ids_from_strings_and_numbers() {
        #[derive(serde::Deserialize)]
        struct T {
            #[serde(with = "id")]
            a: Id,
            #[serde(with = "opt_id", default)]
            b: Option<Id>,
            #[serde(with = "ids", default)]
            c: Vec<Id>,
        }
        let t: T = serde_json::from_str(r#"{"a":"12","b":null,"c":["1",2]}"#).unwrap();
        assert_eq!((t.a, t.b, t.c), (12, None, vec![1, 2]));
    }
}
