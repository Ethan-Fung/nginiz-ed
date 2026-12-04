use std::fmt;

/// The locale used for first-party UI strings.
///
/// `En` is the source language. It is used for the fallback translator and
/// tests, but it is not a user-selectable locale: `init` treats it as an
/// unsupported request and falls back to [`Locale::ZhCn`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Locale {
    ZhCn,
    En,
}

impl Locale {
    pub const DEFAULT: Locale = Locale::ZhCn;

    pub fn parse(requested: &str) -> Option<Self> {
        let normalized = requested.trim().replace('_', "-").to_ascii_lowercase();
        match normalized.as_str() {
            "zh" | "zh-cn" | "zh-hans" | "zh-hans-cn" => Some(Self::ZhCn),
            "en" | "en-us" | "en-gb" => Some(Self::En),
            _ => None,
        }
    }

    pub fn tag(self) -> &'static str {
        match self {
            Self::ZhCn => "zh-CN",
            Self::En => "en",
        }
    }
}

impl fmt::Display for Locale {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.tag())
    }
}

#[cfg(test)]
mod tests {
    use super::Locale;

    #[test]
    fn parses_supported_chinese_tags() {
        for tag in ["zh-CN", "zh_CN", "zh", "zh-Hans", "zh-hans-cn"] {
            assert_eq!(Locale::parse(tag), Some(Locale::ZhCn), "tag={tag}");
        }
    }

    #[test]
    fn parses_source_language_but_not_as_a_supported_locale() {
        assert_eq!(Locale::parse("en"), Some(Locale::En));
        assert_eq!(Locale::parse("en-US"), Some(Locale::En));
    }

    #[test]
    fn rejects_unknown_tags() {
        assert_eq!(Locale::parse("fr"), None);
        assert_eq!(Locale::parse(""), None);
    }
}
