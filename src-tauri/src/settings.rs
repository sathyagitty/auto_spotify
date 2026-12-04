//! User settings: playlist id per pace level and sensitivity, stored as JSON.

use crate::pace::Level;
use crate::pairs::{Pair, Target};
use serde::{Deserialize, Serialize};
use std::path::Path;

fn default_sensitivity() -> f64 {
    1.0
}

/// Non-finite or non-positive values become 1.0; otherwise clamp to 0.1..=10 (as pace.rs).
pub fn sanitize(v: f64) -> f64 {
    if v.is_finite() && v > 0.0 { v.clamp(0.1, 10.0) } else { 1.0 }
}

/// Accepts a number or null; anything unusable becomes the default.
fn de_sensitivity<'de, D: serde::Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
    Ok(Option::<f64>::deserialize(d)?.map_or(1.0, sanitize))
}

/// Non-finite values become 1.0; otherwise clamp to 0.5..=3 (as pace.rs).
pub fn sanitize_switch(v: f64) -> f64 {
    if v.is_finite() { v.clamp(0.5, 3.0) } else { 1.0 }
}

fn de_switch_sensitivity<'de, D: serde::Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
    Ok(Option::<f64>::deserialize(d)?.map_or(1.0, sanitize_switch))
}

const DEFAULT_FOCUS_QUERY: &str = "lofi study focus";
const DEFAULT_POWER_QUERY: &str = "lofi hip hop upbeat";

fn default_focus_query() -> String {
    DEFAULT_FOCUS_QUERY.into()
}
fn default_power_query() -> String {
    DEFAULT_POWER_QUERY.into()
}

/// Trims; empty or whitespace-only becomes None.
fn normalize_id(v: Option<String>) -> Option<String> {
    v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// Keeps a string; null or any other type becomes None instead of failing the whole parse.
fn de_opt_str<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(match serde_json::Value::deserialize(d)? {
        serde_json::Value::String(s) => Some(s),
        _ => None,
    })
}

fn de_client_id<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(normalize_id(de_opt_str(d)?))
}

fn de_focus_query<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(de_opt_str(d)?.unwrap_or_else(default_focus_query))
}
fn de_power_query<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(de_opt_str(d)?.unwrap_or_else(default_power_query))
}

/// Trims app names, drops blanks and case-insensitive duplicates (first spelling wins).
pub fn normalize_apps(apps: &[String]) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    apps.iter()
        .map(|a| a.trim().to_string())
        .filter(|a| !a.is_empty() && seen.insert(a.to_lowercase()))
        .collect()
}

/// Parses each element alone: invalid ones are skipped, app names trimmed, blank names dropped,
/// pairs left without apps skipped. A non-array gives an empty list.
fn de_pairs<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Pair>, D::Error> {
    let serde_json::Value::Array(items) = serde_json::Value::deserialize(d)? else {
        return Ok(Vec::new());
    };
    Ok(items
        .into_iter()
        .filter_map(|v| serde_json::from_value::<Pair>(v).ok())
        .filter_map(|mut p| {
            p.apps = normalize_apps(&p.apps);
            p.name = p.name.trim().to_string();
            if p.name.is_empty() {
                p.name = p.apps.first().cloned().unwrap_or_default();
            }
            (!p.apps.is_empty()).then_some(p)
        })
        .collect())
}

fn default_true() -> bool {
    true
}

/// A bool; null or any other type gives true.
fn de_flag<'de, D: serde::Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    Ok(!matches!(serde_json::Value::deserialize(d)?, serde_json::Value::Bool(false)))
}

pub const MAX_DESKTOPS: usize = 32;

/// Per-desktop rules by index. A non-array gives empty; a bad element becomes None; capped at 32.
fn de_desktops<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Option<Target>>, D::Error> {
    let serde_json::Value::Array(items) = serde_json::Value::deserialize(d)? else {
        return Ok(Vec::new());
    };
    Ok(items
        .into_iter()
        .take(MAX_DESKTOPS)
        .map(|v| serde_json::from_value::<Option<Target>>(v).ok().flatten())
        .collect())
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Settings {
    #[serde(default, deserialize_with = "de_opt_str")]
    pub focus: Option<String>,
    #[serde(default, deserialize_with = "de_opt_str")]
    pub power: Option<String>,
    #[serde(default = "default_sensitivity", deserialize_with = "de_sensitivity")]
    pub sensitivity: f64,
    #[serde(default = "default_sensitivity", deserialize_with = "de_switch_sensitivity")]
    pub switch_sensitivity: f64,
    #[serde(default = "default_focus_query", deserialize_with = "de_focus_query")]
    pub focus_query: String,
    #[serde(default = "default_power_query", deserialize_with = "de_power_query")]
    pub power_query: String,
    #[serde(default, deserialize_with = "de_client_id")]
    pub client_id: Option<String>,
    #[serde(default, deserialize_with = "de_pairs")]
    pub pairs: Vec<Pair>,
    #[serde(default, deserialize_with = "de_desktops")]
    pub desktops: Vec<Option<Target>>,
    #[serde(default = "default_true", deserialize_with = "de_flag")]
    pub use_pace: bool,
    #[serde(default = "default_true", deserialize_with = "de_flag")]
    pub use_pairs: bool,
    #[serde(default = "default_true", deserialize_with = "de_flag")]
    pub use_desktops: bool,
    #[serde(default = "default_true", deserialize_with = "de_flag")]
    pub on_top: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { focus: None, power: None, sensitivity: default_sensitivity(),
            switch_sensitivity: default_sensitivity(),
            focus_query: default_focus_query(),
            power_query: default_power_query(),
            client_id: None,
            pairs: Vec::new(),
            desktops: Vec::new(),
            use_pace: true,
            use_pairs: true,
            use_desktops: true,
            on_top: true,
        }
    }
}

impl Settings {
    pub fn playlist_for(&self, level: Level) -> Option<&str> {
        match level {
            Level::Focus => &self.focus,
            Level::Power => &self.power,
        }
        .as_deref()
    }

    /// Search query for a level; an empty or whitespace query falls back to the level default.
    pub fn query_for(&self, level: Level) -> String {
        let (q, default) = match level {
            Level::Focus => (&self.focus_query, DEFAULT_FOCUS_QUERY),
            Level::Power => (&self.power_query, DEFAULT_POWER_QUERY),
        };
        let q = q.trim();
        if q.is_empty() { default.into() } else { q.into() }
    }
}

/// Loads settings; a missing or corrupt file yields the defaults.
pub fn load(path: &Path) -> Settings {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

pub fn save(path: &Path, s: &Settings) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("create settings dir: {e}"))?;
    }
    let clean = Settings {
        sensitivity: sanitize(s.sensitivity),
        switch_sensitivity: sanitize_switch(s.switch_sensitivity),
        client_id: normalize_id(s.client_id.clone()),
        ..s.clone()
    };
    let json = serde_json::to_string_pretty(&clean).map_err(|e| e.to_string())?;
    std::fs::write(path, json).map_err(|e| format!("write settings: {e}"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn normalize_apps_trims_drops_blanks_and_dupes() {
        let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(normalize_apps(&v(&[" Code ", "", "  ", "code", "Slack"])), v(&["Code", "Slack"]));
    }

    use super::*;

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("auto_spotify_{tag}_{}_{nanos}", std::process::id()))
    }

    #[test]
    fn round_trip() {
        let dir = temp_dir("rt");
        let path = dir.join("nested").join("settings.json");
        let s = Settings {
            focus: None,
            power: Some("c".into()),
            sensitivity: 1.5,
            power_query: "my power".into(),
            client_id: Some("  abc ".into()),
            ..Settings::default()
        };
        save(&path, &s).unwrap();
        let l = load(&path);
        assert_eq!(l.focus, None);
        assert_eq!(l.power.as_deref(), Some("c"));
        assert_eq!(l.sensitivity, 1.5);
        assert_eq!(l.power_query, "my power");
        assert_eq!(l.focus_query, "lofi study focus");
        assert_eq!(l.client_id.as_deref(), Some("abc"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_and_corrupt_give_default() {
        let dir = temp_dir("bad");
        assert_eq!(load(&dir.join("none.json")).sensitivity, 1.0);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        std::fs::write(&path, "{not json").unwrap();
        let l = load(&path);
        assert_eq!(l.sensitivity, 1.0);
        assert!(l.focus.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_sensitivity_defaults_to_one() {
        let s: Settings = serde_json::from_str(r#"{"focus":"x","power":null}"#).unwrap();
        assert_eq!(s.sensitivity, 1.0);
    }

    #[test]
    fn bad_sensitivity_keeps_playlists() {
        let s: Settings =
            serde_json::from_str(r#"{"focus":"x","power":"y","sensitivity":null}"#).unwrap();
        assert_eq!(s.sensitivity, 1.0);
        assert_eq!(s.focus.as_deref(), Some("x"));
        assert_eq!(s.power.as_deref(), Some("y"));

        let dir = temp_dir("nan");
        let path = dir.join("settings.json");
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.0, -2.0] {
            let s = Settings { focus: Some("x".into()), sensitivity: bad, ..Settings::default() };
            save(&path, &s).unwrap();
            let l = load(&path);
            assert_eq!(l.focus.as_deref(), Some("x"));
            assert_eq!(l.sensitivity, 1.0);
        }
        assert_eq!(sanitize(100.0), 10.0);
        assert_eq!(sanitize(0.01), 0.1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn playlist_mapping() {
        let s = Settings { focus: Some("b".into()), power: None, ..Settings::default() };
        assert_eq!(s.playlist_for(Level::Focus), Some("b"));
        assert_eq!(s.playlist_for(Level::Power), None);
    }

    #[test]
    fn old_three_level_file_loads_and_ignores_old_keys() {
        let s: Settings = serde_json::from_str(
            r#"{"calm":"x","focus":"y","fast":"z","calm_query":"q","fast_query":"r","sensitivity":2.5}"#,
        )
        .unwrap();
        assert_eq!(s.focus.as_deref(), Some("y"));
        assert_eq!(s.power, None);
        assert_eq!(s.sensitivity, 2.5);
        assert_eq!(s.query_for(Level::Focus), "lofi study focus");
        assert_eq!(s.query_for(Level::Power), "lofi hip hop upbeat");
        assert_eq!(s.client_id, None);
    }

    #[test]
    fn blank_query_falls_back_and_blank_client_id_is_none() {
        let s: Settings = serde_json::from_str(
            r#"{"focus":null,"power":null,"power_query":"  ","focus_query":" jazz ","client_id":"   "}"#,
        )
        .unwrap();
        assert_eq!(s.query_for(Level::Power), "lofi hip hop upbeat");
        assert_eq!(s.query_for(Level::Focus), "jazz");
        assert_eq!(s.client_id, None);

        let dir = temp_dir("cid");
        let path = dir.join("settings.json");
        let s = Settings { client_id: Some("  ".into()), ..Settings::default() };
        save(&path, &s).unwrap();
        assert_eq!(load(&path).client_id, None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn wrong_type_strings_keep_other_fields() {
        for bad in ["null", "5", "true", r#"{"a":1}"#, "[1]"] {
            for field in ["focus", "power", "focus_query", "power_query", "client_id"] {
                let mut v = serde_json::json!({"focus":"a","power":"b","sensitivity":2.0,
                    "focus_query":"q1","power_query":"q2","client_id":"id"});
                v[field] = serde_json::from_str(bad).unwrap();
                let s: Settings = serde_json::from_value(v).unwrap();
                assert_eq!(s.sensitivity, 2.0);
                let expect = |f: &str, v: &str| if f == field { None } else { Some(v.to_string()) };
                assert_eq!(s.focus, expect("focus", "a"));
                assert_eq!(s.power, expect("power", "b"));
                assert_eq!(s.client_id, expect("client_id", "id"));
                assert_eq!(s.focus_query, expect("focus_query", "q1").unwrap_or("lofi study focus".into()));
                assert_eq!(s.power_query, expect("power_query", "q2").unwrap_or("lofi hip hop upbeat".into()));
            }
        }
    }

    #[test]
    fn pairs_round_trip_and_old_file_loads() {
        use crate::pairs::Target;
        let dir = temp_dir("pairs");
        let path = dir.join("settings.json");
        let pairs = vec![
            Pair { name: "Work".into(), apps: vec!["code".into(), "firefox".into()], target: Target::Focus },
            Pair { name: "game".into(), apps: vec!["game".into()], target: Target::Playlist("pl1".into()) },
        ];
        save(&path, &Settings { pairs: pairs.clone(), ..Settings::default() }).unwrap();
        assert_eq!(load(&path).pairs, pairs);
        let old: Settings = serde_json::from_str(r#"{"focus":"x","sensitivity":2.0}"#).unwrap();
        assert!(old.pairs.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn old_pair_without_name_gets_first_app() {
        let s: Settings = serde_json::from_str(
            r#"{"pairs":[{"apps":[" Code ","x"],"target":{"kind":"focus"}},{"name":" Mine ","apps":["a"],"target":{"kind":"power"}}]}"#,
        )
        .unwrap();
        assert_eq!(s.pairs[0].name, "Code");
        assert_eq!(s.pairs[1].name, "Mine");
    }

    #[test]
    fn bad_pair_entries_are_skipped_and_apps_trimmed() {
        use crate::pairs::Target;
        let s: Settings = serde_json::from_str(
            r#"{"sensitivity":3.0,"pairs":[
                {"apps":[" code ","  "],"target":{"kind":"power"}},
                {"apps":["x"],"target":{"kind":"bogus"}},
                5,
                {"apps":["  ",""],"target":{"kind":"focus"}},
                {"apps":["a"],"target":{"kind":"playlist","id":"p"}}]}"#,
        )
        .unwrap();
        assert_eq!(s.sensitivity, 3.0);
        assert_eq!(s.pairs.len(), 2);
        assert_eq!(s.pairs[0].apps, vec!["code".to_string()]);
        assert_eq!(s.pairs[0].target, Target::Power);
        assert_eq!(s.pairs[1].target, Target::Playlist("p".into()));
    }

    #[test]
    fn duplicate_app_names_load_as_one() {
        let s: Settings = serde_json::from_str(
            r#"{"pairs":[{"apps":["code","Code"," CODE "],"target":{"kind":"focus"}}]}"#,
        )
        .unwrap();
        assert_eq!(s.pairs[0].apps, vec!["code".to_string()]);
    }

    #[test]
    fn wrong_type_pairs_gives_empty_and_keeps_others() {
        for bad in ["null", "5", r#""x""#, r#"{"a":1}"#] {
            let v = serde_json::json!({"sensitivity":2.0,"client_id":"id","focus":"f"});
            let mut v = v;
            v["pairs"] = serde_json::from_str(bad).unwrap();
            let s: Settings = serde_json::from_value(v).unwrap();
            assert!(s.pairs.is_empty());
            assert_eq!(s.sensitivity, 2.0);
            assert_eq!(s.client_id.as_deref(), Some("id"));
            assert_eq!(s.focus.as_deref(), Some("f"));
        }
    }

    #[test]
    fn feature_flags_default_true_and_tolerate_bad_types() {
        let s: Settings = serde_json::from_str("{}").unwrap();
        assert!(s.use_pace && s.use_pairs && s.use_desktops);
        let s: Settings = serde_json::from_str(
            r#"{"use_pace":false,"use_pairs":"no","use_desktops":null,"sensitivity":2}"#,
        )
        .unwrap();
        assert!(!s.use_pace && s.use_pairs && s.use_desktops);
        assert_eq!(s.sensitivity, 2.0);
        let dir = temp_dir("flags");
        let path = dir.join("settings.json");
        save(&path, &Settings { use_pairs: false, ..Settings::default() }).unwrap();
        let l = load(&path);
        assert!(l.use_pace && !l.use_pairs && l.use_desktops);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn desktops_are_tolerant_and_capped() {
        let s: Settings = serde_json::from_str(r#"{"desktops":[null,{"kind":"power"},5,{"kind":"x"},{"kind":"playlist","id":"p"}]}"#).unwrap();
        assert_eq!(s.desktops, vec![None, Some(Target::Power), None, None, Some(Target::Playlist("p".into()))]);
        for bad in ["5", "\"x\"", "null", "{}"] {
            let s: Settings = serde_json::from_str(&format!(r#"{{"desktops":{bad},"sensitivity":2}}"#)).unwrap();
            assert!(s.desktops.is_empty());
            assert_eq!(s.sensitivity, 2.0);
        }
        let many = format!(r#"{{"desktops":[{}]}}"#, vec![r#"{"kind":"focus"}"#; 40].join(","));
        assert_eq!(serde_json::from_str::<Settings>(&many).unwrap().desktops.len(), MAX_DESKTOPS);
    }

    #[test]
    fn switch_sensitivity_tolerant_and_clamped() {
        let d = |j: &str| serde_json::from_str::<Settings>(j).unwrap().switch_sensitivity;
        assert_eq!(d("{}"), 1.0);
        assert_eq!(d(r#"{"switch_sensitivity":null}"#), 1.0);
        assert_eq!(d(r#"{"switch_sensitivity":2.5}"#), 2.5);
        assert_eq!(d(r#"{"switch_sensitivity":0.1}"#), 0.5);
        assert_eq!(d(r#"{"switch_sensitivity":99}"#), 3.0);
        assert_eq!(sanitize_switch(f64::NAN), 1.0);
    }
}
