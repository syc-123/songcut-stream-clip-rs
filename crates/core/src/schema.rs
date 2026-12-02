//! The free-layout schema (web/layout-schema.json): every theme's elements, their original
//! areas, fonts and text sizes. Compiled into the binary, so the studio and the page always
//! read the same file.

use std::sync::OnceLock;

use serde_json::Value;

pub const SCHEMA_JSON: &str = include_str!("../../../web/layout-schema.json");

/// The parsed schema (`{"version": 2, "themes": {theme: {element: {...}}}}`).
pub fn schema() -> &'static Value {
    static SCHEMA: OnceLock<Value> = OnceLock::new();
    SCHEMA.get_or_init(|| serde_json::from_str(SCHEMA_JSON).expect("web/layout-schema.json is valid JSON"))
}

/// The elements of a theme in drawing order (empty for an unknown theme).
pub fn groups(theme: &str) -> Vec<(&'static str, &'static Value)> {
    schema()["themes"][theme]
        .as_object()
        .map(|groups| groups.iter().map(|(key, value)| (key.as_str(), value)).collect())
        .unwrap_or_default()
}

/// The elements the exporter lays out for a theme: the schema groups, plus center-record's
/// fixed full-canvas elements (it has no free layout; studio/layers.py SCHEMA).
pub fn layout_groups(theme: &str) -> Vec<(&'static str, &'static Value)> {
    static CENTER: OnceLock<Vec<(&'static str, Value)>> = OnceLock::new();
    if theme != "center-record" {
        return groups(theme);
    }
    CENTER
        .get_or_init(|| {
            ["cover", "arm", "info", "lyrics", "progress"]
                .into_iter()
                .map(|key| (key, serde_json::json!({"x": 0, "y": 0, "width": 1920, "height": 1080})))
                .collect()
        })
        .iter()
        .map(|(key, spec)| (*key, spec))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_theme_has_its_elements_in_order() {
        let flow: Vec<&str> = groups("flow-player").into_iter().map(|(key, _)| key).collect();
        assert!(flow.contains(&"lyrics") && flow.contains(&"cover"));
        let cover: Vec<&str> = groups("cover-16x9").into_iter().map(|(key, _)| key).collect();
        assert_eq!(cover, ["frame", "extra", "title", "artist"], "drawing order is the file order");
        assert!(groups("no-such-theme").is_empty());
        assert_eq!(schema()["version"], 2);
    }
}
