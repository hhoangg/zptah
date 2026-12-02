//! The pointer tools (`browser_mouse`, `browser_drag`). Stub: the body comes with the pointer
//! path.
use super::ArdiaUpstream;
use serde_json::Value;

impl ArdiaUpstream {
    pub(super) fn pointer_tool(&self, id: i64, name: &str, args: &Value) -> Result<String, String> {
        let _ = (id, args);
        Err(format!("{name} is not implemented yet"))
    }
}
