//! The dashboard's process asks the menu bar's over the pipes the menu bar
//! process starts it with (the dashboard's stdout and stdin): one JSON
//! object a line. A request `{"id":1,"op":"apply-overrides","value":…}`
//! gets `{"id":1,"ok":true,"value":…}` or `{"id":1,"ok":false,"error":…}`.
//! Nothing polls: each side reads its pipe on a thread of its own, and the
//! menu bar process sees the dashboard end as its pipe closing.

use serde_json::{Value, json};

/// Lays the saved `override.yaml` over the running core (a reload).
pub const APPLY_OVERRIDES: &str = "apply-overrides";
/// Turns the override on or off (`value`: a bool), then applies it.
pub const SET_OVERRIDE_ENABLED: &str = "set-override-enabled";

/// A request as it is sent.
pub fn request_line(id: u64, op: &str, value: &Value) -> String {
    json!({ "id": id, "op": op, "value": value }).to_string()
}

/// A request as it arrives: its id, op and value. `None`: not one (a stray
/// line on the pipe).
pub fn parse_request(line: &str) -> Option<(u64, String, Value)> {
    let v: Value = serde_json::from_str(line.trim()).ok()?;
    let id = v.get("id")?.as_u64()?;
    let op = v.get("op")?.as_str()?.to_owned();
    Some((id, op, v.get("value").cloned().unwrap_or(Value::Null)))
}

/// A reply as it is sent.
pub fn reply_line(id: u64, result: &Result<Value, String>) -> String {
    match result {
        Ok(value) => json!({ "id": id, "ok": true, "value": value }).to_string(),
        Err(error) => json!({ "id": id, "ok": false, "error": error }).to_string(),
    }
}

/// A reply as it arrives.
pub fn parse_reply(line: &str) -> Option<(u64, Result<Value, String>)> {
    let v: Value = serde_json::from_str(line.trim()).ok()?;
    let id = v.get("id")?.as_u64()?;
    let result = if v.get("ok").and_then(Value::as_bool) == Some(true) {
        Ok(v.get("value").cloned().unwrap_or(Value::Null))
    } else {
        Err(v.get("error").and_then(Value::as_str).unwrap_or("the menu bar app failed").to_owned())
    };
    Some((id, result))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        let line = request_line(7, SET_OVERRIDE_ENABLED, &json!(false));
        assert_eq!(parse_request(&line), Some((7, SET_OVERRIDE_ENABLED.to_owned(), json!(false))));
        let ok = reply_line(7, &Ok(json!({ "applied": true })));
        assert_eq!(parse_reply(&ok), Some((7, Ok(json!({ "applied": true })))));
        let err = reply_line(8, &Err("bad".into()));
        assert_eq!(parse_reply(&err), Some((8, Err("bad".into()))));
    }

    #[test]
    fn ignores_stray_lines() {
        assert_eq!(parse_request("2026-11-28 log line"), None);
        assert_eq!(parse_request("{\"op\":\"x\"}"), None);
        assert_eq!(parse_reply(""), None);
    }
}
