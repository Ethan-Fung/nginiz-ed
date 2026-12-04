use gpui::App;
use settings::{RegisterSetting, Settings, UiLocale};

/// The persisted UI locale. It is read once during startup; changing it does
/// not reload the running process.
#[derive(Clone, Debug, Default, RegisterSetting)]
pub struct LocalizationSettings {
    pub ui_locale: Option<UiLocale>,
}

impl Settings for LocalizationSettings {
    fn from_settings(content: &settings::SettingsContent) -> Self {
        Self {
            ui_locale: content.ui_locale,
        }
    }
}

/// Locks the interface language before any menus or windows are built.
///
/// `main` calls this after `settings::init` and before `zed::init`. Tests that
/// do not call this path keep using the English source strings.
pub(crate) fn init(cx: &mut App) {
    let locale = LocalizationSettings::get_global(cx)
        .ui_locale
        .unwrap_or_default();

    match i18n::init(locale.tag()) {
        i18n::InitOutcome::Applied(locale) => {
            log::info!("UI locale initialized: {locale}");
        }
        i18n::InitOutcome::Fallback { requested, applied } => {
            log::warn!("Unsupported ui_locale `{requested}`; using {applied}");
        }
        i18n::InitOutcome::AlreadyInitialized(locale) => {
            log::debug!("UI locale already initialized: {locale}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::LocalizationSettings;
    use settings::{Settings as _, UiLocale};

    #[test]
    fn reads_ui_locale_from_settings_content() {
        let mut content = settings::SettingsContent::default();
        content.ui_locale = Some(UiLocale::ZhCn);

        let settings = LocalizationSettings::from_settings(&content);
        assert_eq!(settings.ui_locale, Some(UiLocale::ZhCn));
    }

    #[test]
    fn defaults_to_simplified_chinese() {
        let content = settings::SettingsContent::default();
        let settings = LocalizationSettings::from_settings(&content);
        let locale = settings.ui_locale.unwrap_or_default();

        assert_eq!(locale, UiLocale::ZhCn);
        assert_eq!(locale.tag(), "zh-CN");
    }
}
