use std::collections::HashMap;

use anyhow::Result;
use gpui_shared_string::SharedString;

use crate::locale::Locale;
use crate::resource::Resource;

/// The immutable translation table for one locale.
pub struct Translator {
    locale: Locale,
    common: HashMap<&'static str, &'static str>,
    namespaces: HashMap<&'static str, HashMap<&'static str, &'static str>>,
}

impl Translator {
    pub fn from_json(locale: Locale, json: &str) -> Result<Self> {
        let resource = crate::resource::parse(json)?;
        Ok(Self::from_resource(locale, resource))
    }

    pub fn embedded() -> Result<Self> {
        let resource = crate::resource::embedded()?;
        Ok(Self::from_resource(Locale::ZhCn, resource))
    }

    pub fn empty(locale: Locale) -> Self {
        Self {
            locale,
            common: HashMap::new(),
            namespaces: HashMap::new(),
        }
    }

    pub fn source_only() -> Self {
        Self::empty(Locale::En)
    }

    pub fn locale(&self) -> Locale {
        self.locale
    }

    pub fn get(&self, key: &str) -> Option<&'static str> {
        self.common.get(key).copied()
    }

    pub fn get_in(&self, namespace: &str, key: &str) -> Option<&'static str> {
        self.namespaces
            .get(namespace)
            .and_then(|entries| entries.get(key))
            .copied()
    }

    fn from_resource(locale: Locale, resource: Resource) -> Self {
        Self {
            locale,
            common: resource.common,
            namespaces: resource.namespaces,
        }
    }
}

pub fn translate(source: &'static str) -> SharedString {
    match crate::translator().get(source) {
        Some(value) => SharedString::new_static(value),
        None => SharedString::new_static(source),
    }
}

pub fn translate_in(namespace: &'static str, source: &'static str) -> SharedString {
    match crate::translator().get_in(namespace, source) {
        Some(value) => SharedString::new_static(value),
        None => SharedString::new_static(source),
    }
}

/// Translates a data-driven `&'static str` (for example a settings page title
/// kept in English in `page_data.rs` and translated by the renderer).
pub fn translate_dynamic(source: &'static str) -> SharedString {
    translate(source)
}

/// Translates a runtime key in a namespace. Returns `None` when no translation
/// exists so callers can apply their own fallback (for example
/// `humanize_action_name` for actions).
pub fn translate_dynamic_in(namespace: &'static str, key: &str) -> Option<SharedString> {
    crate::translator()
        .get_in(namespace, key)
        .map(SharedString::new_static)
}

/// Translates a runtime source string. Used where the source text is computed
/// at runtime (for example humanized action names or entries loaded from
/// settings data) and a missing entry must fall back to the source text.
pub fn translate_runtime(source: &str) -> Option<SharedString> {
    crate::translator().get(source).map(SharedString::new_static)
}

/// Namespaced variant of [`translate_runtime`] for data-driven UI strings.
pub fn translate_runtime_in(namespace: &'static str, source: &str) -> Option<SharedString> {
    crate::translator()
        .get_in(namespace, source)
        .map(SharedString::new_static)
}

pub fn translate_action(action_name: &str) -> Option<SharedString> {
    translate_dynamic_in("action", action_name)
}

/// Translates a humanized action name (for example `editor: toggle tab bar`)
/// for display in the command palette and the keymap editor. Falls back to the
/// English name when the action has no entry.
pub fn translate_action_label(humanized_name: &str) -> SharedString {
    translate_runtime_in("action", humanized_name)
        .unwrap_or_else(|| SharedString::from(humanized_name))
}

pub fn translate_with(
    source: &'static str,
    template: &'static str,
    args: &[(&str, String)],
) -> SharedString {
    let template = crate::translator().get(source).unwrap_or(template);
    SharedString::from(substitute(template, args))
}

pub fn translate_with_in(
    namespace: &'static str,
    source: &'static str,
    template: &'static str,
    args: &[(&str, String)],
) -> SharedString {
    let template = crate::translator()
        .get_in(namespace, source)
        .unwrap_or(template);
    SharedString::from(substitute(template, args))
}

/// Replaces `{name}` placeholders in `template`.
///
/// `{{` and `}}` are literal braces. Unknown placeholders and unmatched braces
/// are preserved instead of being silently dropped; the resource checker
/// reports placeholder mismatches so they do not reach users unnoticed.
pub(crate) fn substitute(template: &str, args: &[(&str, String)]) -> String {
    let mut result = String::with_capacity(template.len());
    let mut chars = template.chars().peekable();

    while let Some(character) = chars.next() {
        if character == '{' {
            if chars.peek() == Some(&'{') {
                chars.next();
                result.push('{');
                continue;
            }

            let mut name = String::new();
            let mut closed = false;
            while let Some(&next) = chars.peek() {
                if next == '}' {
                    chars.next();
                    closed = true;
                    break;
                }
                if next.is_ascii_alphanumeric() || next == '_' {
                    name.push(next);
                    chars.next();
                } else {
                    break;
                }
            }

            if closed && is_valid_placeholder_name(&name) {
                if let Some((_, value)) = args.iter().find(|(argument, _)| *argument == name) {
                    result.push_str(value);
                } else {
                    result.push('{');
                    result.push_str(&name);
                    result.push('}');
                }
            } else {
                result.push('{');
                result.push_str(&name);
                if closed {
                    result.push('}');
                }
            }
        } else if character == '}' {
            if chars.peek() == Some(&'}') {
                chars.next();
                result.push('}');
            } else {
                result.push('}');
            }
        } else {
            result.push(character);
        }
    }

    result
}

fn is_valid_placeholder_name(name: &str) -> bool {
    let mut characters = name.chars();
    match characters.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' => characters
            .all(|character| character.is_ascii_alphanumeric() || character == '_'),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::{Translator, substitute};
    use crate::locale::Locale;

    fn translator() -> Translator {
        Translator::from_json(
            Locale::ZhCn,
            r#"{
                "$common": {
                    "Open": "打开",
                    "Hello {name}": "你好 {name}",
                    "{first} then {second}": "{second} 然后 {first}",
                    "Braces {{literal}}": "花括号 {{literal}}"
                },
                "menu": { "Open": "打开菜单" }
            }"#,
        )
        .expect("test resource should parse")
    }

    #[test]
    fn common_lookup_and_fallback_are_separate() {
        let translator = translator();
        assert_eq!(translator.get("Open"), Some("打开"));
        assert_eq!(translator.get("Missing"), None);
        assert_eq!(translator.get_in("menu", "Open"), Some("打开菜单"));
        assert_eq!(translator.get_in("missing", "Open"), None);
    }

    #[test]
    fn lookup_accepts_runtime_keys() {
        let translator = translator();
        let key = String::from("Open");
        assert_eq!(translator.get(&key), Some("打开"));
    }

    #[test]
    fn substitutes_named_placeholders_in_any_order() {
        assert_eq!(
            substitute("Hello {name}", &[("name", "Zed".to_owned())]),
            "Hello Zed"
        );
        assert_eq!(
            substitute(
                "{first} then {second}",
                &[("first", "A".to_owned()), ("second", "B".to_owned())]
            ),
            "A then B"
        );
    }

    #[test]
    fn preserves_missing_placeholders_and_escaped_braces() {
        assert_eq!(substitute("Hello {name}", &[]), "Hello {name}");
        assert_eq!(substitute("Braces {{literal}}", &[]), "Braces {literal}");
        assert_eq!(substitute("{invalid name}", &[]), "{invalid name}");
        assert_eq!(substitute("unclosed {name", &[]), "unclosed {name");
    }

    #[test]
    fn ignores_extra_arguments() {
        assert_eq!(
            substitute(
                "Hello {name}",
                &[("name", "Zed".to_owned()), ("extra", "ignored".to_owned())]
            ),
            "Hello Zed"
        );
    }

    #[test]
    fn rejects_invalid_resource_json() {
        assert!(Translator::from_json(Locale::ZhCn, "{").is_err());
        assert!(Translator::from_json(Locale::ZhCn, r#"{"$common": []}"#).is_err());
    }
}
