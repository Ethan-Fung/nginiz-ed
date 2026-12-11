use gpui::{Hsla, Rgba, white};
use settings::{RegisterSetting, Settings, SettingsContent};

/// The settings for SVG previews.
#[derive(Clone, Copy, Debug, RegisterSetting)]
pub struct SvgPreviewSettings {
    /// The color drawn behind transparent SVG content.
    pub background: Hsla,
    /// Whether to open SVG files in the preview automatically.
    pub open_svg_files_in_preview: bool,
}

impl Default for SvgPreviewSettings {
    fn default() -> Self {
        Self {
            background: white(),
            open_svg_files_in_preview: true,
        }
    }
}

impl Settings for SvgPreviewSettings {
    fn from_settings(content: &SettingsContent) -> Self {
        let settings = content.svg_preview.as_ref();

        let background = settings
            .and_then(|settings| settings.background.as_ref())
            .map(|background| match Rgba::try_from(background) {
                Ok(color) => Hsla::from(color),
                Err(error) => {
                    log::warn!("invalid svg_preview.background: {error:#}");
                    white()
                }
            })
            .unwrap_or_else(white);

        let open_svg_files_in_preview = settings
            .and_then(|settings| settings.open_svg_files_in_preview)
            .unwrap_or(true);

        Self {
            background,
            open_svg_files_in_preview,
        }
    }
}
