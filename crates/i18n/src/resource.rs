use std::collections::HashMap;

use anyhow::{Context as _, Result, anyhow};
use serde_json::Value;

/// The parsed `zh-CN` resource.
///
/// Values are leaked once at startup so lookups can hand `&'static str` to
/// `SharedString::new_static`. The resource is embedded in the binary and its
/// size is bounded, so this is a deliberate one-time allocation rather than a
/// per-lookup allocation.
#[derive(Default)]
pub struct Resource {
    pub common: HashMap<&'static str, &'static str>,
    pub namespaces: HashMap<&'static str, HashMap<&'static str, &'static str>>,
}

pub fn embedded() -> Result<Resource> {
    parse(include_str!("../locales/zh-CN.json"))
}

pub fn parse(json: &str) -> Result<Resource> {
    let value: Value = serde_json::from_str(json).context("failed to parse i18n resource JSON")?;
    let object = value
        .as_object()
        .ok_or_else(|| anyhow!("i18n resource root must be a JSON object"))?;

    let mut resource = Resource::default();
    for (namespace, entries) in object {
        let entries = entries.as_object().ok_or_else(|| {
            anyhow!("i18n resource namespace `{namespace}` must be a JSON object")
        })?;

        let target = if namespace == "$common" {
            &mut resource.common
        } else {
            resource
                .namespaces
                .entry(leak(namespace))
                .or_default()
        };

        for (key, value) in entries {
            let value = value.as_str().ok_or_else(|| {
                anyhow!("i18n resource entry `{namespace}.{key}` must be a string")
            })?;
            target.insert(leak(key), leak(value));
        }
    }

    Ok(resource)
}

fn leak(value: &str) -> &'static str {
    Box::leak(value.to_owned().into_boxed_str())
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn parses_common_and_namespaced_entries() {
        let resource = parse(
            r#"{
                "$common": { "Open": "打开", "Hello {name}": "你好 {name}" },
                "menu": { "Open": "打开菜单" }
            }"#,
        )
        .expect("resource should parse");

        assert_eq!(resource.common.get("Open"), Some(&"打开"));
        assert_eq!(
            resource.common.get("Hello {name}"),
            Some(&"你好 {name}")
        );
        assert_eq!(
            resource
                .namespaces
                .get("menu")
                .and_then(|entries| entries.get("Open")),
            Some(&"打开菜单")
        );
    }

    #[test]
    fn rejects_non_object_root() {
        assert!(parse("[]").is_err());
        assert!(parse("\"hello\"").is_err());
    }

    #[test]
    fn rejects_non_string_entries() {
        assert!(parse(r#"{"$common": {"Open": 1}}"#).is_err());
        assert!(parse(r#"{"menu": []}"#).is_err());
    }
}
