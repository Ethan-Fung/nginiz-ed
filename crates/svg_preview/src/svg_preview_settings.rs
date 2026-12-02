use gpui::{Hsla, Rgba, white};
use settings::{RegisterSetting, Settings, SettingsContent};

/// The settings for SVG previews.
#[derive(Clone, Copy, Debug, RegisterSetting)]
pub struct SvgPreviewSettings {
    /// The color drawn behind transparent SVG content.
    pub background: Hsla,
}

impl Default for SvgPreviewSettings {
    fn default() -> Self {
        Self {
            background: white(),
        }
    }
}

impl Settings for SvgPreviewSettings {
    fn from_settings(content: &SettingsContent) -> Self {
        let Some(background) = content
            .svg_preview
            .as_ref()
            .and_then(|settings| settings.background.as_ref())
        else {
            return Self::default();
        };

        match Rgba::try_from(background) {
            Ok(color) => Self {
                background: Hsla::from(color),
            },
            Err(error) => {
                log::warn!("invalid svg_preview.background: {error:#}");
                Self::default()
            }
        }
    }
}
