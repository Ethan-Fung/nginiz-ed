mod locale;
mod resource;
mod translator;

use std::sync::OnceLock;

pub use locale::Locale;
pub use translator::{
    Translator, translate, translate_action, translate_action as tr_action,
    translate_action_label, translate_dynamic, translate_dynamic as tr_dyn, translate_dynamic_in,
    translate_dynamic_in as tr_dyn_in, translate_in, translate_runtime, translate_runtime_in,
    translate_with, translate_with_in,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InitOutcome {
    Applied(Locale),
    Fallback { requested: String, applied: Locale },
    AlreadyInitialized(Locale),
}

static TRANSLATOR: OnceLock<Translator> = OnceLock::new();
static FALLBACK: OnceLock<Translator> = OnceLock::new();

/// Locks the UI language for this process.
///
/// Production calls this once from `main` after settings are loaded and before
/// any menus or windows are built. Only `zh-CN` (and its Chinese aliases) is
/// supported; everything else, including `en`, falls back to `zh-CN`. English
/// remains available as the source-string fallback for missing entries, but it
/// is not a user-selectable locale.
pub fn init(requested: &str) -> InitOutcome {
    let requested_locale = Locale::parse(requested);
    let applied = Locale::ZhCn;

    let loaded = match Translator::embedded() {
        Ok(translator) => translator,
        Err(error) => {
            log::error!("failed to load embedded zh-CN localization: {error:#}");
            Translator::empty(applied)
        }
    };

    if TRANSLATOR.set(loaded).is_err() {
        return InitOutcome::AlreadyInitialized(translator().locale());
    }

    if requested_locale == Some(Locale::ZhCn) {
        InitOutcome::Applied(applied)
    } else {
        InitOutcome::Fallback {
            requested: requested.to_owned(),
            applied,
        }
    }
}

pub(crate) fn translator() -> &'static Translator {
    if let Some(translator) = TRANSLATOR.get() {
        return translator;
    }

    FALLBACK.get_or_init(|| {
        log::warn!("i18n used before initialization; falling back to English source strings");
        Translator::source_only()
    })
}

/// Translates a static source string. Missing entries fall back to the English
/// source string rather than exposing a key.
#[macro_export]
macro_rules! tr {
    ($msg:literal) => {
        $crate::translate($msg)
    };
    (ctxt = $ctxt:literal, $msg:literal) => {
        $crate::translate_in($ctxt, $msg)
    };
    ($msg:literal, $($name:ident = $value:expr),+ $(,)?) => {{
        let args = [$( (stringify!($name), $value.to_string()) ),+];
        $crate::translate_with($msg, $msg, &args)
    }};
    (ctxt = $ctxt:literal, $msg:literal, $($name:ident = $value:expr),+ $(,)?) => {{
        let args = [$( (stringify!($name), $value.to_string()) ),+];
        $crate::translate_with_in($ctxt, $msg, $msg, &args)
    }};
}

/// Context-aware translation for strings whose English source is shared by
/// different meanings (for example the menu item "Open" and a button "Open").
#[macro_export]
macro_rules! trc {
    ($ctxt:literal, $msg:literal) => {
        $crate::translate_in($ctxt, $msg)
    };
    ($ctxt:literal, $msg:literal, $($name:ident = $value:expr),+ $(,)?) => {{
        let args = [$( (stringify!($name), $value.to_string()) ),+];
        $crate::translate_with_in($ctxt, $msg, $msg, &args)
    }};
}

#[cfg(test)]
mod tests {
    use super::{InitOutcome, Locale, init};

    #[test]
    fn embedded_resource_contains_pilot_entries() {
        let translator = super::Translator::embedded().expect("embedded resource parses");
        assert_eq!(translator.get("Open"), Some("打开"));
        assert_eq!(translator.get_in("menu", "Open"), Some("打开菜单"));
    }

    #[test]
    fn embedded_resource_contains_settings_and_action_entries() {
        let translator = super::Translator::embedded().expect("embedded resource parses");
        assert_eq!(translator.get_in("settings", "General"), Some("通用"));
        assert_eq!(
            translator.get_in("settings", "Interface language"),
            Some("界面语言")
        );
        assert_eq!(
            translator.get_in("action", "editor: move down"),
            Some("编辑器：向下移动")
        );
    }

    #[test]
    fn init_locks_chinese_and_macros_translate() {
        let outcome = init("zh-CN");
        assert!(
            matches!(
                outcome,
                InitOutcome::Applied(Locale::ZhCn) | InitOutcome::AlreadyInitialized(Locale::ZhCn)
            ),
            "unexpected init outcome: {outcome:?}"
        );

        assert_eq!(tr!("Open").as_ref(), "打开");
        assert_eq!(tr!("Hello {name}", name = "Zed").as_ref(), "你好 Zed");
        assert_eq!(
            tr!("Welcome back to Nginized").as_ref(),
            "欢迎回来，Nginized"
        );
        assert_eq!(trc!("menu", "Open").as_ref(), "打开菜单");
        assert_eq!(
            super::translate("Definitely Missing For Test").as_ref(),
            "Definitely Missing For Test"
        );
        assert_eq!(
            super::translate_runtime(&String::from("Open")).as_deref(),
            Some("打开")
        );
        assert_eq!(
            super::translate_action_label("editor: backspace").as_ref(),
            "编辑器：退格"
        );
        assert_eq!(super::translate_action_label("unknown: missing").as_ref(), "unknown: missing");
        assert_eq!(super::translate_runtime("Definitely Missing For Test"), None);
    }

    #[test]
    fn init_falls_back_for_unsupported_locale() {
        let outcome = init("fr");
        assert!(
            matches!(
                outcome,
                InitOutcome::Fallback { .. }
                    | InitOutcome::AlreadyInitialized(Locale::ZhCn)
            ),
            "unexpected init outcome: {outcome:?}"
        );
    }
}
