use std::sync::Arc;
use std::{path::Path, str};

use gpui::{App, SharedString};
use settings_content::FolderIndicator;
use theme::{GlobalTheme, IconTheme, ThemeRegistry};
use util::paths::PathExt;

#[derive(Debug)]
pub struct FileIcons {
    icon_theme: Arc<IconTheme>,
}

/// What a panel draws ahead of a directory's name, in render order.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct FolderIndicators {
    pub chevron: Option<SharedString>,
    pub icon: Option<SharedString>,
}

impl FileIcons {
    pub fn get(cx: &App) -> Self {
        Self {
            icon_theme: GlobalTheme::icon_theme(cx).clone(),
        }
    }

    pub fn get_icon(path: &Path, cx: &App) -> Option<SharedString> {
        let this = Self::get(cx);

        let get_icon_from_suffix = |suffix: &str| -> Option<SharedString> {
            this.icon_theme
                .file_stems
                .get(suffix)
                .or_else(|| this.icon_theme.file_suffixes.get(suffix))
                .and_then(|typ| this.get_icon_for_type(typ, cx))
        };
        // TODO: Associate a type with the languages and have the file's language
        //       override these associations

        if let Some(mut typ) = path.file_name().and_then(|typ| typ.to_str()) {
            // check if file name is in suffixes
            // e.g. catch file named `eslint.config.js` instead of `.eslint.config.js`
            let maybe_path = get_icon_from_suffix(typ);
            if maybe_path.is_some() {
                return maybe_path;
            }

            let mut first_prefix = None;
            while let Some((prefix, suffix)) = typ.split_once('.') {
                first_prefix.get_or_insert(prefix);
                let maybe_path = get_icon_from_suffix(suffix);
                if maybe_path.is_some() {
                    return maybe_path;
                }
                typ = suffix;
            }
            if let Some(prefix) = first_prefix.and_then(get_icon_from_suffix) {
                // check if stem (before first dot) is in stems
                // e.g. catch file named `Dockerfile.prod` or `Podfile.lock`
                return Some(prefix);
            }
        }

        // handle cases where the file extension is made up of multiple important
        // parts (e.g Component.stories.tsx) that refer to an alternative icon style
        if let Some(suffix) = path.multiple_extensions() {
            let maybe_path = get_icon_from_suffix(suffix.as_str());
            if maybe_path.is_some() {
                return maybe_path;
            }
        }

        // primary case: check if the files extension or the hidden file name
        // matches some icon path
        if let Some(suffix) = path.extension_or_hidden_file_name() {
            let maybe_path = get_icon_from_suffix(suffix);
            if maybe_path.is_some() {
                return maybe_path;
            }
        }

        // this _should_ only happen when the file is hidden (has leading '.')
        // and is not a "special" file we have an icon (e.g. not `.eslint.config.js`)
        // that should be caught above. In the remaining cases, we want to check
        // for a normal supported extension e.g. `.data.json` -> `json`
        let extension = path.extension().and_then(|ext| ext.to_str());
        if let Some(extension) = extension {
            let maybe_path = get_icon_from_suffix(extension);
            if maybe_path.is_some() {
                return maybe_path;
            }
        }
        this.get_icon_for_type("default", cx)
    }

    fn default_icon_theme(cx: &App) -> Option<Arc<IconTheme>> {
        let theme_registry = ThemeRegistry::global(cx);
        theme_registry.default_icon_theme().ok()
    }

    pub fn get_icon_for_type(&self, typ: &str, cx: &App) -> Option<SharedString> {
        let icon_theme = GlobalTheme::icon_theme(cx);
        if let Some(icon_definition) = icon_theme.file_icons.get(typ) {
            return Some(icon_definition.path.clone());
        }

        // The built-in theme keeps the historical `None` result for unknown
        // types so callers can fall back to their own dedicated icons. Only an
        // external theme may fall back to its own default file icon.
        if icon_theme.name.as_ref() == theme::DEFAULT_ICON_THEME_NAME {
            return None;
        }
        icon_theme
            .file_icons
            .get("default")
            .map(|icon_definition| icon_definition.path.clone())
    }

    pub fn get_folder_icon(expanded: bool, path: &Path, cx: &App) -> Option<SharedString> {
        fn get_folder_icon(
            icon_theme: &Arc<IconTheme>,
            path: &Path,
            expanded: bool,
        ) -> Option<SharedString> {
            let name = path.file_name()?.to_str()?.trim();
            if name.is_empty() {
                return None;
            }

            let directory_icons = icon_theme.named_directory_icons.get(name)?;

            if expanded {
                directory_icons.expanded.clone()
            } else {
                directory_icons.collapsed.clone()
            }
        }

        get_folder_icon(GlobalTheme::icon_theme(cx), path, expanded)
            .or_else(|| {
                Self::default_icon_theme(cx)
                    .and_then(|icon_theme| get_folder_icon(&icon_theme, path, expanded))
            })
            .or_else(|| {
                // If we can't find a specific folder icon for the folder at the given path, fall back to the generic folder
                // icon.
                Self::get_generic_folder_icon(expanded, cx)
            })
    }

    fn get_generic_folder_icon(expanded: bool, cx: &App) -> Option<SharedString> {
        fn get_generic_folder_icon(
            icon_theme: &Arc<IconTheme>,
            expanded: bool,
        ) -> Option<SharedString> {
            if expanded {
                icon_theme.directory_icons.expanded.clone()
            } else {
                icon_theme.directory_icons.collapsed.clone()
            }
        }

        get_generic_folder_icon(GlobalTheme::icon_theme(cx), expanded).or_else(|| {
            Self::default_icon_theme(cx)
                .and_then(|icon_theme| get_generic_folder_icon(&icon_theme, expanded))
        })
    }

    pub fn get_chevron_icon(expanded: bool, cx: &App) -> Option<SharedString> {
        fn get_chevron_icon(icon_theme: &Arc<IconTheme>, expanded: bool) -> Option<SharedString> {
            if expanded {
                icon_theme.chevron_icons.expanded.clone()
            } else {
                icon_theme.chevron_icons.collapsed.clone()
            }
        }

        get_chevron_icon(GlobalTheme::icon_theme(cx), expanded).or_else(|| {
            Self::default_icon_theme(cx)
                .and_then(|icon_theme| get_chevron_icon(&icon_theme, expanded))
        })
    }

    /// Resolves what a panel should draw ahead of a directory's name. Shared by every
    /// panel that exposes a `folder_indicator` setting so they stay in agreement.
    pub fn get_folder_indicators(
        indicator: FolderIndicator,
        expanded: bool,
        path: &Path,
        cx: &App,
    ) -> FolderIndicators {
        let chevron = indicator
            .shows_chevron()
            .then(|| Self::get_chevron_icon(expanded, cx))
            .flatten();
        let icon = indicator
            .shows_icon()
            .then(|| Self::get_folder_icon(expanded, path, cx))
            .flatten();

        FolderIndicators { chevron, icon }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[gpui::test]
    fn test_folder_indicators_per_setting(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            theme::init(theme::LoadThemes::JustBase, cx);
        });

        let path = PathBuf::from("plain-directory");

        cx.update(|cx| {
            let icon_only =
                FileIcons::get_folder_indicators(FolderIndicator::Icon, false, &path, cx);
            assert_eq!(icon_only.chevron, None);
            assert_eq!(
                icon_only.icon,
                Some("icons/color/file_icons/folder.svg".into()),
                "`icon` should draw the folder icon and no chevron"
            );

            let chevron_only =
                FileIcons::get_folder_indicators(FolderIndicator::Chevron, false, &path, cx);
            assert_eq!(
                chevron_only.chevron,
                Some("icons/file_icons/chevron_right.svg".into())
            );
            assert_eq!(
                chevron_only.icon, None,
                "`chevron` should draw the chevron and no folder icon"
            );

            let both = FileIcons::get_folder_indicators(FolderIndicator::Both, false, &path, cx);
            assert_eq!(
                both.chevron,
                Some("icons/file_icons/chevron_right.svg".into())
            );
            assert_eq!(both.icon, Some("icons/color/file_icons/folder.svg".into()));
        });
    }

    #[gpui::test]
    fn test_folder_indicators_reflect_expanded_state(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            theme::init(theme::LoadThemes::JustBase, cx);
        });

        let path = PathBuf::from("plain-directory");

        cx.update(|cx| {
            let collapsed =
                FileIcons::get_folder_indicators(FolderIndicator::Both, false, &path, cx);
            assert_eq!(
                collapsed.chevron,
                Some("icons/file_icons/chevron_right.svg".into())
            );
            assert_eq!(
                collapsed.icon,
                Some("icons/color/file_icons/folder.svg".into())
            );

            let expanded = FileIcons::get_folder_indicators(FolderIndicator::Both, true, &path, cx);
            assert_eq!(
                expanded.chevron,
                Some("icons/file_icons/chevron_down.svg".into())
            );
            assert_eq!(
                expanded.icon,
                Some("icons/color/file_icons/folder_open.svg".into())
            );
        });
    }

    #[gpui::test]
    fn test_folder_indicator_default_is_icon(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            theme::init(theme::LoadThemes::JustBase, cx);
        });

        let path = PathBuf::from("plain-directory");

        cx.update(|cx| {
            let default =
                FileIcons::get_folder_indicators(FolderIndicator::default(), false, &path, cx);
            assert_eq!(
                default,
                FileIcons::get_folder_indicators(FolderIndicator::Icon, false, &path, cx),
                "the default must stay `icon` so existing users see no change"
            );
        });
    }

    #[gpui::test]
    fn test_suffix_matches_take_precedence_over_prefixes(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            theme::init(theme::LoadThemes::JustBase, cx);
        });

        cx.update(|cx| {
            assert_eq!(
                FileIcons::get_icon("mod.rs".as_ref(), cx),
                Some("icons/color/file_icons/rust.svg".into())
            );
            assert_eq!(
                FileIcons::get_icon("Dockerfile.rs".as_ref(), cx),
                Some("icons/color/file_icons/rust.svg".into())
            );
            assert_eq!(
                FileIcons::get_icon("go.mod".as_ref(), cx),
                Some("icons/color/file_icons/go.svg".into())
            );
        });
    }

    #[gpui::test]
    fn test_named_directories_use_colored_icons(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            theme::init(theme::LoadThemes::JustBase, cx);
        });

        cx.update(|cx| {
            let collapsed =
                FileIcons::get_folder_icon(false, "web/src".as_ref(), cx).expect("src icon");
            let expanded =
                FileIcons::get_folder_icon(true, "web/src".as_ref(), cx).expect("open src icon");
            assert_eq!(collapsed.as_ref(), "icons/color/file_icons/folder_src.svg");
            assert_eq!(
                expanded.as_ref(),
                "icons/color/file_icons/folder_src_open.svg"
            );

            assert_eq!(
                FileIcons::get_folder_icon(false, "web/tests".as_ref(), cx).as_deref(),
                Some("icons/color/file_icons/folder_test.svg")
            );
            assert_eq!(
                FileIcons::get_folder_icon(false, "plain-directory".as_ref(), cx).as_deref(),
                Some("icons/color/file_icons/folder.svg")
            );
        });
    }

    #[gpui::test]
    fn test_common_files_resolve_to_colored_icons(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            theme::init(theme::LoadThemes::JustBase, cx);
        });

        cx.update(|cx| {
            for (file, expected) in [
                ("src/main.rs", "icons/color/file_icons/rust.svg"),
                ("web/App.vue", "icons/color/file_icons/vue.svg"),
                ("web/main.ts", "icons/color/file_icons/typescript.svg"),
                ("package.json", "icons/color/file_icons/npm.svg"),
                ("pom.xml", "icons/color/file_icons/maven.svg"),
                ("build.ps1", "icons/color/file_icons/powershell.svg"),
                ("Makefile", "icons/color/file_icons/makefile.svg"),
                ("README.md", "icons/color/file_icons/markdown.svg"),
                ("LICENSE", "icons/color/file_icons/license.svg"),
                ("release.zip", "icons/color/file_icons/archive.svg"),
                ("spec.pdf", "icons/color/file_icons/pdf.svg"),
                ("src/main/java/App.java", "icons/color/file_icons/java.svg"),
                (
                    "application.properties",
                    "icons/color/file_icons/properties.svg",
                ),
                ("unknown.extension", "icons/color/file_icons/default.svg"),
            ] {
                assert_eq!(
                    FileIcons::get_icon(file.as_ref(), cx).as_deref(),
                    Some(expected),
                    "unexpected icon for {file}"
                );
            }
        });
    }

    #[gpui::test]
    fn test_default_icon_theme_unknown_types_stay_unresolved(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            theme::init(theme::LoadThemes::JustBase, cx);
        });

        cx.update(|cx| {
            for typ in ["bash", "jupyter", "sh", "unknown-language"] {
                assert_eq!(
                    FileIcons::get(cx).get_icon_for_type(typ, cx),
                    None,
                    "the built-in theme must let callers provide their own {typ} fallback"
                );
            }
            assert_eq!(
                FileIcons::get(cx).get_icon_for_type("rust", cx),
                Some("icons/color/file_icons/rust.svg".into())
            );
            assert_eq!(
                FileIcons::get(cx).get_icon_for_type("default", cx),
                Some("icons/color/file_icons/default.svg".into())
            );
        });
    }

    const EXTERNAL_TEST_ICON_THEMES: &[u8] = br#"{
        "name": "External Test Family",
        "author": "Test",
        "themes": [
            {
                "name": "External Json Only",
                "appearance": "dark",
                "directory_icons": {
                    "collapsed": "folders/folder.svg",
                    "expanded": "folders/folder_open.svg"
                },
                "file_icons": {
                    "default": { "path": "files/default.svg" },
                    "json": { "path": "files/json.svg" },
                    "rust": { "path": "files/rust.svg" }
                }
            },
            {
                "name": "External Minimal",
                "appearance": "dark",
                "file_icons": {
                    "json": { "path": "files/json.svg" }
                }
            }
        ]
    }"#;

    fn external_icon_path(relative: &str) -> SharedString {
        Path::new("external/icons")
            .join(relative)
            .to_string_lossy()
            .into_owned()
            .into()
    }

    #[gpui::test]
    fn test_external_icon_theme_does_not_fall_back_to_colored_default_icons(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(|cx| {
            theme::init(theme::LoadThemes::JustBase, cx);
        });
        let registry = cx.update(|cx| ThemeRegistry::global(cx));
        registry
            .load_icon_theme(
                Path::new("external/icon_themes/theme.json"),
                Path::new("external/icons"),
                EXTERNAL_TEST_ICON_THEMES.to_vec(),
            )
            .expect("external icon theme fixture should load");
        let external = registry
            .get_icon_theme("External Json Only")
            .expect("external theme should be registered");
        let json_icon = external_icon_path("files/json.svg");
        let rust_icon = external_icon_path("files/rust.svg");
        let default_icon = external_icon_path("files/default.svg");
        let generic_folder = external_icon_path("folders/folder.svg");

        cx.update(|cx| {
            GlobalTheme::update_icon_theme(cx, external.clone());

            for file in [
                "package.json",
                "pom.xml",
                "build.ps1",
                "app.properties",
                "spec.pdf",
                "data.xml",
                "archive.zip",
                "notes.txt",
                "Makefile",
                "tsconfig.json",
                "unknown.extension",
            ] {
                let icon = FileIcons::get_icon(Path::new(file), cx)
                    .unwrap_or_else(|| panic!("external theme should resolve {file}"));
                assert!(
                    !icon.starts_with("icons/color/"),
                    "external theme must not resolve {file} to built-in colored icon {icon}"
                );
            }

            assert_eq!(
                FileIcons::get_icon(Path::new("package.json"), cx),
                Some(json_icon.clone()),
                "package.json should use the external theme's own json icon"
            );
            assert_eq!(
                FileIcons::get_icon(Path::new("data.jsonc"), cx),
                Some(json_icon.clone())
            );
            assert_eq!(
                FileIcons::get_icon(Path::new("main.rs"), cx),
                Some(rust_icon.clone()),
                "defined external icon keys may use inherited default suffix associations"
            );
            assert_eq!(
                FileIcons::get(cx).get_icon_for_type("unknown-language", cx),
                Some(default_icon.clone()),
                "an external theme should fall back to its own default icon for unknown types"
            );
            for file in [
                "pom.xml",
                "build.ps1",
                "app.properties",
                "spec.pdf",
                "archive.zip",
                "Makefile",
                "unknown.extension",
            ] {
                assert_eq!(
                    FileIcons::get_icon(Path::new(file), cx),
                    Some(default_icon.clone()),
                    "{file} should only use the external theme's default icon"
                );
            }
            assert_eq!(
                FileIcons::get_folder_icon(false, Path::new("src"), cx),
                Some(generic_folder.clone()),
                "named folders should fall back to the external theme's generic folder"
            );
            assert_eq!(
                FileIcons::get_folder_icon(true, Path::new("src"), cx),
                Some(external_icon_path("folders/folder_open.svg")),
            );
        });

        let minimal = registry
            .get_icon_theme("External Minimal")
            .expect("minimal external theme should be registered");
        cx.update(|cx| {
            GlobalTheme::update_icon_theme(cx, minimal);
            assert_eq!(
                FileIcons::get_icon(Path::new("package.json"), cx),
                Some(json_icon.clone())
            );
            for file in ["main.rs", "pom.xml", "unknown.extension"] {
                let icon = FileIcons::get_icon(Path::new(file), cx);
                assert!(
                    icon.is_none(),
                    "{file} must not fall back to built-in colored icons when the external theme lacks the key: {icon:?}"
                );
            }
            assert_eq!(
                FileIcons::get(cx).get_icon_for_type("unknown-language", cx),
                None,
                "an external theme without a default icon must not borrow the built-in default"
            );
        });
    }
}
