//! Android owns persistence. Rust decides which profile is selected and
//! produces the single preference transaction used by the service and tile.
use crate::{config::Profile, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use zeroize::Zeroizing;

pub const SAVED: &str = "PROFILE.";
const CURRENT: &str = "CURRENT_PROFILE";
const INVALID: &str = "PROFILE: Invalid transaction";

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
enum Change {
    Migrate {
        label: String,
        current: Value,
        records: BTreeMap<String, String>,
    },
    Select {
        patch: Value,
        previous: Option<String>,
        active: bool,
    },
}

pub fn free_name(label: &str, names: &BTreeSet<String>) -> String {
    for n in 1..=names.len() + 1 {
        let name = format!("{label} {n}");
        if !names.contains(&name) {
            return name;
        }
    }
    unreachable!("more candidates than occupied names")
}

pub fn normalized(flat: &Value) -> Result<Profile> {
    Profile::from_preferences(&Zeroizing::new(
        serde_json::to_vec(flat).map_err(|_| INVALID)?,
    ))
}

// Always include unset folders, so an earlier profile's custom CA and log
// locations cannot leak into the next selection.
fn select(mut patch: Value, previous: Option<&str>, active: bool) -> Result<Value> {
    let name = patch[CURRENT].as_str().ok_or(INVALID)?;
    let key = format!("{SAVED}{name}");
    let record = match patch.get(&key) {
        Some(value) => value.as_str(),
        None => previous,
    };
    let selected = record
        .filter(|_| !name.is_empty())
        .and_then(|raw| Profile::parse(raw.as_bytes()).ok());
    if selected.is_none() {
        patch[CURRENT] = json!("");
    }
    let values = selected.unwrap_or_default().preferences();
    let changes = patch.as_object_mut().ok_or(INVALID)?;
    changes.extend(values.as_object().ok_or(INVALID)?.clone());
    if !active {
        changes.insert("HOME_STATUS".into(), Value::Null);
    }
    Ok(patch)
}

pub fn transaction(data: &[u8]) -> Result<Value> {
    match serde_json::from_slice(data).map_err(|_| INVALID)? {
        Change::Select {
            patch,
            previous,
            active,
        } => select(patch, previous.as_deref(), active),
        Change::Migrate {
            label,
            current,
            records,
        } => {
            let working = normalized(&current)?;
            let empty = normalized(&json!({}))?;
            // Comparison includes passwords, routing and certificate paths.
            // Set order and omitted default keys have no effect.
            let pristine = working == empty;
            let mut patch = json!({});
            for (name, raw) in &records {
                let Ok(saved) = Profile::parse(raw.as_bytes()) else {
                    continue;
                };
                if !name.is_empty() && (pristine || normalized(&saved.preferences())? == working) {
                    patch[CURRENT] = json!(name);
                    return select(patch, Some(raw), false);
                }
            }
            if !pristine {
                let name = free_name(&label, &records.into_keys().collect());
                patch[format!("{SAVED}{name}")] =
                    json!(serde_json::to_string(&working).map_err(|_| INVALID)?);
                patch[CURRENT] = json!(name);
                return select(patch, None, false);
            }
            Ok(json!({ "CURRENT_PROFILE": "" }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn change(input: Value) -> Value {
        transaction(input.to_string().as_bytes()).unwrap()
    }
    #[test]
    fn migration_matches_sets_and_keeps_distinct_accounts() {
        let mut input = json!({"action":"migrate","label":"Home",
            "current":{"HOME_HOSTNAME":"vpn","PPP_AUTH_PROTOCOLS":["PAP","MSCHAPv2"]},
            "records":{"Home 1":"bad", "Дом": r#"{"stringSetting":{"HOME_HOSTNAME":"vpn"}}"#}});
        assert_eq!(change(input.clone())[CURRENT], "Дом");
        input["current"]["HOME_PASSWORD"] = json!("changed");
        let patch = change(input);
        assert_eq!(patch[CURRENT], "Home 2");
        assert_eq!(patch["HOME_PASSWORD"], "changed");
        assert!(patch.get("PROFILE.Дом").is_none());
        assert!(patch.get("PROFILE.Home 1").is_none());
    }
    #[test]
    fn selection_prefers_new_record_and_resets_stale_folders() {
        let patch = change(json!({"action":"select","active":true,
            "patch":{"CURRENT_PROFILE":"A","PROFILE.A":r#"{"stringSetting":{"HOME_HOSTNAME":"new"}}"#},
            "previous":r#"{"stringSetting":{"HOME_HOSTNAME":"old"}}"#}));
        assert_eq!(patch["HOME_HOSTNAME"], "new");
        assert_eq!(patch["SSL_CERT_DIR"], "");
        assert_eq!(patch["LOG_DIR"], "");
        assert!(patch.get("HOME_STATUS").is_none());
        let cleared = change(json!({"action":"select","active":false,
            "patch":{"CURRENT_PROFILE":"A","PROFILE.A":null},
            "previous":r#"{"stringSetting":{"HOME_HOSTNAME":"old"}}"#}));
        assert_eq!(cleared[CURRENT], "");
        assert_eq!(cleared["HOME_HOSTNAME"], "");
        assert!(cleared["HOME_STATUS"].is_null());
    }
}
