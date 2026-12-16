mod decorated_icon;
mod icon_decoration;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

pub use decorated_icon::*;
use gpui::{
    AnimationElement, AnyElement, Hsla, ImgResourceLoader, IntoElement, Rems, Resource,
    TimedTransformation, Transformation, img, svg,
};
pub use icon_decoration::*;
pub use icons::*;
use theme::Appearance;

use crate::traits::transformable::Transformable;
use crate::{Indicator, prelude::*};

pub const HIERARCHY_ICON_SLOT: f32 = 20.;
pub const HIERARCHY_ICON_CANVAS: f32 = 16.;
pub const HIERARCHY_ICON_PADDING: f32 = 2.;

/// A file, folder, or file-type icon inside a tree-like hierarchy. The outer
/// slot is fixed so rows, drag previews, and decorations share one geometry.
#[derive(IntoElement)]
pub struct HierarchyIcon {
    icon: Icon,
}

impl HierarchyIcon {
    pub fn new(icon: Icon) -> Self {
        Self { icon }
    }
}

impl RenderOnce for HierarchyIcon {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        div()
            .debug_selector(|| "hierarchy-icon".to_owned())
            .size(rems_from_px(HIERARCHY_ICON_SLOT))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .child(
                self.icon
                    .size(IconSize::Custom(rems_from_px(HIERARCHY_ICON_CANVAS))),
            )
    }
}

#[derive(IntoElement)]
pub enum AnyIcon {
    Icon(Icon),
    AnimatedIcon(AnimationElement<Icon>),
}

impl AnyIcon {
    /// Returns a new [`AnyIcon`] after applying the given mapping function
    /// to the contained [`Icon`].
    pub fn map(self, f: impl FnOnce(Icon) -> Icon) -> Self {
        match self {
            Self::Icon(icon) => Self::Icon(f(icon)),
            Self::AnimatedIcon(animated_icon) => Self::AnimatedIcon(animated_icon.map_element(f)),
        }
    }
}

impl From<Icon> for AnyIcon {
    fn from(value: Icon) -> Self {
        Self::Icon(value)
    }
}

impl From<AnimationElement<Icon>> for AnyIcon {
    fn from(value: AnimationElement<Icon>) -> Self {
        Self::AnimatedIcon(value)
    }
}

impl RenderOnce for AnyIcon {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        match self {
            Self::Icon(icon) => icon.into_any_element(),
            Self::AnimatedIcon(animated_icon) => animated_icon.into_any_element(),
        }
    }
}

#[derive(Default, PartialEq, Copy, Clone)]
pub enum IconSize {
    /// 10px
    Indicator,
    /// 12px
    XSmall,
    /// 14px
    Small,
    #[default]
    /// 16px
    Medium,
    /// 48px
    XLarge,
    Custom(Rems),
}

impl IconSize {
    pub fn rems(self) -> Rems {
        match self {
            IconSize::Indicator => rems_from_px(10_f32),
            IconSize::XSmall => rems_from_px(12_f32),
            IconSize::Small => rems_from_px(14_f32),
            IconSize::Medium => rems_from_px(16_f32),
            IconSize::XLarge => rems_from_px(48_f32),
            IconSize::Custom(size) => size,
        }
    }

    /// Returns the individual components of the square that contains this [`IconSize`].
    ///
    /// The returned tuple contains:
    ///   1. The length of one side of the square
    ///   2. The padding of one side of the square
    pub fn square_components(&self, window: &mut Window, cx: &mut App) -> (Pixels, Pixels) {
        let icon_size = self.rems() * window.rem_size();
        let padding = match self {
            IconSize::Indicator => DynamicSpacing::Base00.px(cx),
            IconSize::XSmall => DynamicSpacing::Base02.px(cx),
            IconSize::Small => DynamicSpacing::Base02.px(cx),
            IconSize::Medium => DynamicSpacing::Base02.px(cx),
            IconSize::XLarge => DynamicSpacing::Base02.px(cx),
            // TODO: Wire into dynamic spacing
            IconSize::Custom(size) => size.to_pixels(window.rem_size()),
        };

        (icon_size, padding)
    }

    /// Returns the length of a side of the square that contains this [`IconSize`], with padding.
    pub fn square(&self, window: &mut Window, cx: &mut App) -> Pixels {
        let (icon_size, padding) = self.square_components(window, cx);

        icon_size + padding * 2.
    }
}

impl From<IconName> for Icon {
    fn from(icon: IconName) -> Self {
        Icon::new(icon)
    }
}

pub fn git_hosting_provider_icon(provider_name: &str) -> IconName {
    match provider_name {
        "Bitbucket" => IconName::Bitbucket,
        "Chromium" => IconName::Gerrit,
        "Codeberg" => IconName::Codeberg,
        "Forgejo Self-Hosted" => IconName::Forgejo,
        "GitHub" => IconName::Github,
        "GitLab" => IconName::Gitlab,
        "Gitea" => IconName::Gitea,
        "SourceHut" => IconName::Sourcehut,
        _ => IconName::Link,
    }
}

/// The source of an icon.
#[derive(Clone)]
enum IconSource {
    /// An SVG embedded in the Zed binary.
    Embedded(SharedString),
    /// A polychrome SVG embedded in the Zed binary.
    ///
    /// Unlike [`IconSource::Embedded`], this is rasterized as an image so its
    /// original colors are preserved instead of being replaced by `text_color`.
    EmbeddedImage {
        dark: SharedString,
        light: SharedString,
    },
    /// An image file located at the specified path.
    ///
    /// Currently our SVG renderer is missing support for rendering polychrome SVGs.
    ///
    /// In order to support icon themes, we render the icons as images instead.
    External(Arc<Path>),
    /// An SVG not embedded in the Zed binary.
    ExternalSvg(SharedString),
}

#[derive(Clone, IntoElement, RegisterComponent)]
pub struct Icon {
    source: IconSource,
    color: Color,
    group_hover_color: Option<Color>,
    size: Rems,
    opacity: f32,
    transformation: Transformation,
    rotation_period: Option<Duration>,
}

impl Icon {
    pub fn new(icon: IconName) -> Self {
        let asset = icon.asset();
        let source = if asset.polychrome {
            let dark: SharedString = asset.canonical.into();
            let light: SharedString = match asset.light {
                Some(path) => path.into(),
                None => dark.clone(),
            };
            IconSource::EmbeddedImage { dark, light }
        } else {
            IconSource::Embedded(asset.canonical.into())
        };
        Self {
            source,
            color: Color::default(),
            group_hover_color: None,
            size: IconSize::default().rems(),
            opacity: 1.,
            transformation: Transformation::default(),
            rotation_period: None,
        }
    }

    /// Create an icon from a path. Uses a heuristic to determine if it's embedded or external:
    /// - Paths starting with "icons/color/" are treated as embedded polychrome images
    /// - Paths starting with "icons/" are treated as embedded SVGs
    /// - Other paths are treated as external raster images (from icon themes)
    pub fn from_path(path: impl Into<SharedString>) -> Self {
        let path = path.into();
        let source = if let Some(variants) = icons::polychrome_variants(path.as_ref()) {
            let dark: SharedString = variants.dark.into();
            let light: SharedString = match variants.light {
                Some(light) => light.into(),
                None => dark.clone(),
            };
            IconSource::EmbeddedImage { dark, light }
        } else if path.starts_with("icons/color/") {
            IconSource::EmbeddedImage {
                dark: path.clone(),
                light: path,
            }
        } else if path.starts_with("icons/") {
            IconSource::Embedded(path)
        } else {
            IconSource::External(Arc::from(PathBuf::from(path.as_ref())))
        };
        Self {
            source,
            color: Color::default(),
            group_hover_color: None,
            size: IconSize::default().rems(),
            opacity: 1.,
            transformation: Transformation::default(),
            rotation_period: None,
        }
    }

    pub fn from_external_svg(svg: SharedString) -> Self {
        Self {
            source: IconSource::ExternalSvg(svg),
            color: Color::default(),
            group_hover_color: None,
            size: IconSize::default().rems(),
            opacity: 1.,
            transformation: Transformation::default(),
            rotation_period: None,
        }
    }

    pub fn preload(&self, cx: &mut App) {
        if let IconSource::External(path) = &self.source {
            drop(cx.fetch_asset::<ImgResourceLoader>(&Resource::Path(path.clone())));
        }
    }

    pub fn color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }

    pub fn size(mut self, size: IconSize) -> Self {
        self.size = size.rems();
        self
    }

    /// Sets the color used while the enclosing unnamed (`""`) group is hovered,
    /// such as the one set up by [`crate::ButtonLike`].
    ///
    /// Not to be exposed outside of the `ui` crate.
    pub(crate) fn group_hover_color(mut self, color: impl Into<Option<Color>>) -> Self {
        self.group_hover_color = color.into();
        self
    }

    /// Sets a custom size for the icon, in [`Rems`].
    ///
    /// Not to be exposed outside of the `ui` crate.
    pub(crate) fn custom_size(mut self, size: Rems) -> Self {
        self.size = size;
        self
    }

    /// Controls the opacity of polychrome embedded images. Monochrome SVGs keep
    /// using their tint color so existing theme-based disabled styling is unchanged.
    pub(crate) fn opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity;
        self
    }
}

impl Transformable for Icon {
    fn transform(mut self, transformation: Transformation) -> Self {
        self.transformation = transformation;
        self
    }

    /// Has no effect on icons loaded from raster image files.
    fn animate_rotation(mut self, period: Duration) -> Self {
        self.rotation_period = Some(period);
        self
    }
}

impl RenderOnce for Icon {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let color = self.color.color(cx);
        let svg = match self.source {
            IconSource::Embedded(path) => svg().path(path),
            IconSource::EmbeddedImage { dark, light } => {
                let path = if cx.theme().appearance() == Appearance::Light {
                    light
                } else {
                    dark
                };
                return img(path)
                    .size(self.size)
                    .flex_none()
                    .opacity(self.opacity)
                    .into_any_element();
            }
            IconSource::ExternalSvg(path) => svg().external_path(path),
            IconSource::External(path) => {
                return img(path)
                    .size(self.size)
                    .flex_none()
                    .text_color(color)
                    .into_any_element();
            }
        };
        let group_hover_color = self.group_hover_color.map(|color| color.color(cx));

        svg.with_transformation(self.transformation)
            .when_some(self.rotation_period, |svg, period| {
                svg.with_timed_transformation(TimedTransformation::rotation(
                    period,
                    self.transformation,
                ))
            })
            .size(self.size)
            .flex_none()
            .text_color(color)
            .when_some(group_hover_color, |this, hover_color| {
                this.group_hover("", |style| style.text_color(hover_color))
            })
            .into_any_element()
    }
}

#[derive(IntoElement)]
pub struct IconWithIndicator {
    icon: Icon,
    indicator: Option<Indicator>,
    indicator_border_color: Option<Hsla>,
}

impl IconWithIndicator {
    pub fn new(icon: Icon, indicator: Option<Indicator>) -> Self {
        Self {
            icon,
            indicator,
            indicator_border_color: None,
        }
    }

    pub fn indicator(mut self, indicator: Option<Indicator>) -> Self {
        self.indicator = indicator;
        self
    }

    pub fn indicator_color(mut self, color: Color) -> Self {
        if let Some(indicator) = self.indicator.as_mut() {
            indicator.color = color;
        }
        self
    }

    pub fn indicator_border_color(mut self, color: Option<Hsla>) -> Self {
        self.indicator_border_color = color;
        self
    }
}

impl RenderOnce for IconWithIndicator {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let indicator_border_color = self
            .indicator_border_color
            .unwrap_or_else(|| cx.theme().colors().elevated_surface_background);

        div()
            .relative()
            .child(self.icon)
            .when_some(self.indicator, |this, indicator| {
                this.child(
                    div()
                        .absolute()
                        .size_2p5()
                        .border_2()
                        .border_color(indicator_border_color)
                        .rounded_full()
                        .bottom_neg_0p5()
                        .right_neg_0p5()
                        .child(indicator),
                )
            })
    }
}

impl Component for Icon {
    fn scope() -> ComponentScope {
        ComponentScope::Images
    }

    fn description() -> &'static str {
        "A versatile icon component that supports SVG and image-based icons \
        with customizable size, color, and transformations."
    }

    fn preview(_window: &mut Window, cx: &mut App) -> AnyElement {
        v_flex()
            .gap_6()
            .children(vec![
                example_group_with_title(
                    "Sizes",
                    vec![single_example(
                        "XSmall, Small, Default, Large",
                        h_flex()
                            .gap_1()
                            .child(Icon::new(IconName::Star).size(IconSize::XSmall))
                            .child(Icon::new(IconName::Star).size(IconSize::Small))
                            .child(Icon::new(IconName::Star))
                            .child(Icon::new(IconName::Star).size(IconSize::XLarge))
                            .into_any_element(),
                    )],
                ),
                example_group(vec![single_example(
                    "All Icons",
                    h_flex()
                        .image_cache(gpui::retain_all("all icons"))
                        .flex_wrap()
                        .gap_2()
                        .children(<IconName as strum::IntoEnumIterator>::iter().map(
                            |icon_name: IconName| {
                                let name: SharedString = format!("{icon_name:?}").into();
                                v_flex()
                                    .min_w_0()
                                    .w_24()
                                    .p_1p5()
                                    .gap_2()
                                    .border_1()
                                    .border_color(cx.theme().colors().border_variant)
                                    .bg(cx.theme().colors().element_disabled)
                                    .rounded_sm()
                                    .items_center()
                                    .child(Icon::new(icon_name))
                                    .child(Label::new(name).size(LabelSize::XSmall).truncate())
                            },
                        ))
                        .into_any_element(),
                )]),
            ])
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PURE_ICON_BUTTON_CANVAS, PURE_ICON_BUTTON_PADDING, PURE_ICON_BUTTON_SIDE};
    use gpui::{TestAppContext, px};

    #[test]
    fn icon_size_tokens_match_the_approved_geometry() {
        assert_eq!(
            HIERARCHY_ICON_SLOT,
            HIERARCHY_ICON_CANVAS + 2. * HIERARCHY_ICON_PADDING
        );
        assert_eq!(
            (
                HIERARCHY_ICON_SLOT,
                HIERARCHY_ICON_CANVAS,
                HIERARCHY_ICON_PADDING
            ),
            (20., 16., 2.)
        );
        assert_eq!(
            PURE_ICON_BUTTON_SIDE,
            PURE_ICON_BUTTON_CANVAS + 2. * PURE_ICON_BUTTON_PADDING
        );
        assert_eq!(
            (
                PURE_ICON_BUTTON_SIDE,
                PURE_ICON_BUTTON_CANVAS,
                PURE_ICON_BUTTON_PADDING
            ),
            (32., 24., 4.)
        );
    }

    struct HierarchySlotView;

    impl Render for HierarchySlotView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div().child(HierarchyIcon::new(Icon::new(IconName::FileRust)))
        }
    }

    #[gpui::test]
    fn hierarchy_icon_occupies_a_20_pixel_slot(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let settings_store = settings::SettingsStore::test(cx);
            cx.set_global(settings_store);
            theme_settings::init(theme::LoadThemes::JustBase, cx);
        });
        let (_view, cx) = cx.add_window_view(|_, _| HierarchySlotView);
        let bounds = cx
            .debug_bounds("hierarchy-icon")
            .expect("hierarchy icon slot bounds");
        assert_eq!(bounds.size.width, px(HIERARCHY_ICON_SLOT));
        assert_eq!(bounds.size.height, px(HIERARCHY_ICON_SLOT));
    }
}
