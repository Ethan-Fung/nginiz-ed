use std::sync::Arc;
use std::{
    fmt::Debug,
    path::{Path, PathBuf},
};

use anyhow::Result;
use collections::HashMap;
use gpui::{App, AssetSource, Global, SharedString};
use parking_lot::RwLock;
use thiserror::Error;

use crate::{
    Appearance, AppearanceContent, ChevronIcons, DEFAULT_ICON_THEME_NAME, DirectoryIcons,
    IconDefinition, IconTheme, Theme, ThemeFamily, default_icon_theme, deserialize_icon_theme,
};

/// The metadata for a theme.
#[derive(Debug, Clone)]
pub struct ThemeMeta {
    /// The name of the theme.
    pub name: SharedString,
    /// The appearance of the theme.
    pub appearance: Appearance,
}

/// An error indicating that the theme with the given name was not found.
#[derive(Debug, Error, Clone)]
#[error("theme not found: {0}")]
pub struct ThemeNotFoundError(pub SharedString);

/// An error indicating that the icon theme with the given name was not found.
#[derive(Debug, Error, Clone)]
#[error("icon theme not found: {0}")]
pub struct IconThemeNotFoundError(pub SharedString);

/// The global [`ThemeRegistry`].
///
/// This newtype exists for obtaining a unique [`TypeId`](std::any::TypeId) when
/// inserting the [`ThemeRegistry`] into the context as a global.
///
/// This should not be exposed outside of this module.
#[derive(Default)]
struct GlobalThemeRegistry(Arc<ThemeRegistry>);

impl std::ops::DerefMut for GlobalThemeRegistry {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl std::ops::Deref for GlobalThemeRegistry {
    type Target = Arc<ThemeRegistry>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Global for GlobalThemeRegistry {}

struct ThemeRegistryState {
    themes: HashMap<SharedString, Arc<Theme>>,
    icon_themes: HashMap<SharedString, Arc<IconTheme>>,
    loaded_icon_theme: Option<LoadedIconTheme>,
    /// Whether the extensions have been loaded yet.
    extensions_loaded: bool,
}

/// The registry for themes.
pub struct ThemeRegistry {
    state: RwLock<ThemeRegistryState>,
    assets: Box<dyn AssetSource>,
}

struct LoadedIconTheme {
    path: PathBuf,
    icons_root_dir: PathBuf,
    contents: Vec<u8>,
}

impl ThemeRegistry {
    /// Returns the global [`ThemeRegistry`].
    pub fn global(cx: &App) -> Arc<Self> {
        cx.global::<GlobalThemeRegistry>().0.clone()
    }

    /// Returns the global [`ThemeRegistry`].
    ///
    /// Inserts a default [`ThemeRegistry`] if one does not yet exist.
    pub fn default_global(cx: &mut App) -> Arc<Self> {
        cx.default_global::<GlobalThemeRegistry>().0.clone()
    }

    /// Returns the global [`ThemeRegistry`] if it exists.
    pub fn try_global(cx: &mut App) -> Option<Arc<Self>> {
        cx.try_global::<GlobalThemeRegistry>().map(|t| t.0.clone())
    }

    /// Sets the global [`ThemeRegistry`].
    pub(crate) fn set_global(assets: Box<dyn AssetSource>, cx: &mut App) {
        cx.set_global(GlobalThemeRegistry(Arc::new(ThemeRegistry::new(assets))));
    }

    /// Returns the asset source used by this registry.
    pub fn assets(&self) -> &dyn AssetSource {
        self.assets.as_ref()
    }

    /// Creates a new [`ThemeRegistry`] with the given [`AssetSource`].
    pub fn new(assets: Box<dyn AssetSource>) -> Self {
        let registry = Self {
            state: RwLock::new(ThemeRegistryState {
                themes: HashMap::default(),
                icon_themes: HashMap::default(),
                loaded_icon_theme: None,
                extensions_loaded: false,
            }),
            assets,
        };

        // We're loading the Zed default theme, as we need a theme to be loaded
        // for tests.
        registry.insert_theme_families([crate::fallback_themes::zed_default_themes()]);

        let default_icon_theme = crate::default_icon_theme();
        registry
            .state
            .write()
            .icon_themes
            .insert(default_icon_theme.name.clone(), default_icon_theme);

        registry
    }

    /// Returns whether the extensions have been loaded.
    pub fn extensions_loaded(&self) -> bool {
        self.state.read().extensions_loaded
    }

    /// Sets the flag indicating that the extensions have loaded.
    pub fn set_extensions_loaded(&self) {
        let mut state = self.state.write();
        state.extensions_loaded = true;
        state.loaded_icon_theme = None;
    }

    /// Inserts the given theme families into the registry.
    pub fn insert_theme_families(&self, families: impl IntoIterator<Item = ThemeFamily>) {
        for family in families.into_iter() {
            self.insert_themes(family.themes);
        }
    }

    /// Registers theme families for use in tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn register_test_themes(&self, families: impl IntoIterator<Item = ThemeFamily>) {
        self.insert_theme_families(families);
    }

    /// Registers icon themes for use in tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn register_test_icon_themes(&self, icon_themes: impl IntoIterator<Item = IconTheme>) {
        let mut state = self.state.write();
        state.loaded_icon_theme = None;
        for icon_theme in icon_themes {
            state
                .icon_themes
                .insert(icon_theme.name.clone(), Arc::new(icon_theme));
        }
    }

    /// Inserts the given themes into the registry.
    pub fn insert_themes(&self, themes: impl IntoIterator<Item = Theme>) {
        let mut state = self.state.write();
        for theme in themes.into_iter() {
            state.themes.insert(theme.name.clone(), Arc::new(theme));
        }
    }

    /// Removes the themes with the given names from the registry.
    pub fn remove_user_themes(&self, themes_to_remove: &[SharedString]) {
        self.state
            .write()
            .themes
            .retain(|name, _| !themes_to_remove.contains(name))
    }

    /// Removes all themes from the registry.
    pub fn clear(&self) {
        self.state.write().themes.clear();
    }

    /// Returns the names of all themes in the registry.
    pub fn list_names(&self) -> Vec<SharedString> {
        let mut names = self.state.read().themes.keys().cloned().collect::<Vec<_>>();
        names.sort();
        names
    }

    /// Returns the metadata of all themes in the registry.
    pub fn list(&self) -> Vec<ThemeMeta> {
        self.state
            .read()
            .themes
            .values()
            .map(|theme| ThemeMeta {
                name: theme.name.clone(),
                appearance: theme.appearance(),
            })
            .collect()
    }

    /// Returns the theme with the given name.
    pub fn get(&self, name: &str) -> Result<Arc<Theme>, ThemeNotFoundError> {
        self.state
            .read()
            .themes
            .get(name)
            .ok_or_else(|| ThemeNotFoundError(name.to_string().into()))
            .cloned()
    }

    /// Returns the default icon theme.
    pub fn default_icon_theme(&self) -> Result<Arc<IconTheme>, IconThemeNotFoundError> {
        self.get_icon_theme(DEFAULT_ICON_THEME_NAME)
    }

    /// Returns the metadata of all icon themes in the registry.
    pub fn list_icon_themes(&self) -> Vec<ThemeMeta> {
        self.state
            .read()
            .icon_themes
            .values()
            .map(|theme| ThemeMeta {
                name: theme.name.clone(),
                appearance: theme.appearance,
            })
            .collect()
    }

    /// Returns the icon theme with the specified name.
    pub fn get_icon_theme(&self, name: &str) -> Result<Arc<IconTheme>, IconThemeNotFoundError> {
        self.state
            .read()
            .icon_themes
            .get(name)
            .ok_or_else(|| IconThemeNotFoundError(name.to_string().into()))
            .cloned()
    }

    /// Removes the icon themes with the given names from the registry.
    pub fn remove_icon_themes(&self, icon_themes_to_remove: &[SharedString]) {
        let mut state = self.state.write();
        if !icon_themes_to_remove.is_empty() {
            state.loaded_icon_theme = None;
        }
        state
            .icon_themes
            .retain(|name, _| !icon_themes_to_remove.contains(name))
    }

    /// Loads the icon theme from the icon theme family and adds it to the registry.
    ///
    /// The `icons_root_dir` parameter indicates the root directory from which
    /// the relative paths to icons in the theme should be resolved against.
    pub fn load_icon_theme(
        &self,
        path: &Path,
        icons_root_dir: &Path,
        contents: Vec<u8>,
    ) -> Result<()> {
        if self
            .state
            .read()
            .loaded_icon_theme
            .as_ref()
            .is_some_and(|loaded| {
                loaded.path == path
                    && loaded.icons_root_dir == icons_root_dir
                    && loaded.contents == contents
            })
        {
            return Ok(());
        }

        let icon_theme_family = deserialize_icon_theme(&contents)?;
        let resolve_icon_path = |path: SharedString| {
            icons_root_dir
                .join(path.as_ref())
                .to_string_lossy()
                .to_string()
                .into()
        };

        let default_icon_theme = default_icon_theme();

        let mut state = self.state.write();
        for icon_theme in icon_theme_family.themes {
            // Default associations are only useful to a third-party theme when
            // it defines the icon key they point at. Inheriting associations
            // for keys the theme lacks would silently resolve them to the
            // built-in colored icons instead of the theme's own files.
            let inherited_stems = default_icon_theme
                .file_stems
                .iter()
                .filter(|(_, icon_key)| icon_theme.file_icons.contains_key(icon_key.as_str()))
                .map(|(stem, icon_key)| (stem.clone(), icon_key.clone()));
            let inherited_suffixes = default_icon_theme
                .file_suffixes
                .iter()
                .filter(|(_, icon_key)| icon_theme.file_icons.contains_key(icon_key.as_str()))
                .map(|(suffix, icon_key)| (suffix.clone(), icon_key.clone()));
            let mut file_stems: HashMap<String, String> = inherited_stems.collect();
            file_stems.extend(icon_theme.file_stems);
            let mut file_suffixes: HashMap<String, String> = inherited_suffixes.collect();
            file_suffixes.extend(icon_theme.file_suffixes);

            // The built-in named folders are a colored default, not a fallback for
            // third-party themes. Keep an external theme's generic folders for names
            // it does not override itself.
            let fallback_directory_icons = DirectoryIcons {
                collapsed: icon_theme
                    .directory_icons
                    .collapsed
                    .as_ref()
                    .map(|path| resolve_icon_path(path.clone())),
                expanded: icon_theme
                    .directory_icons
                    .expanded
                    .as_ref()
                    .map(|path| resolve_icon_path(path.clone())),
            };
            let mut named_directory_icons: HashMap<String, DirectoryIcons> = default_icon_theme
                .named_directory_icons
                .keys()
                .map(|name| (name.clone(), fallback_directory_icons.clone()))
                .collect();
            for (name, icons) in icon_theme.named_directory_icons {
                let fallback = named_directory_icons
                    .get(&name)
                    .cloned()
                    .unwrap_or_else(|| fallback_directory_icons.clone());
                named_directory_icons.insert(
                    name,
                    DirectoryIcons {
                        collapsed: icons
                            .collapsed
                            .map(resolve_icon_path)
                            .or(fallback.collapsed),
                        expanded: icons.expanded.map(resolve_icon_path).or(fallback.expanded),
                    },
                );
            }

            let icon_theme = IconTheme {
                id: uuid::Uuid::new_v4().to_string(),
                name: icon_theme.name.into(),
                appearance: match icon_theme.appearance {
                    AppearanceContent::Light => Appearance::Light,
                    AppearanceContent::Dark => Appearance::Dark,
                },
                directory_icons: DirectoryIcons {
                    collapsed: icon_theme.directory_icons.collapsed.map(resolve_icon_path),
                    expanded: icon_theme.directory_icons.expanded.map(resolve_icon_path),
                },
                named_directory_icons,
                chevron_icons: ChevronIcons {
                    collapsed: icon_theme.chevron_icons.collapsed.map(resolve_icon_path),
                    expanded: icon_theme.chevron_icons.expanded.map(resolve_icon_path),
                },
                file_stems,
                file_suffixes,
                file_icons: icon_theme
                    .file_icons
                    .into_iter()
                    .map(|(key, icon)| {
                        (
                            key,
                            IconDefinition {
                                path: resolve_icon_path(icon.path),
                            },
                        )
                    })
                    .collect(),
            };

            state
                .icon_themes
                .insert(icon_theme.name.clone(), Arc::new(icon_theme));
        }
        state.loaded_icon_theme = (!state.extensions_loaded).then(|| LoadedIconTheme {
            path: path.to_path_buf(),
            icons_root_dir: icons_root_dir.to_path_buf(),
            contents,
        });

        Ok(())
    }
}

impl Default for ThemeRegistry {
    fn default() -> Self {
        Self::new(Box::new(()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXTERNAL_ICON_THEMES: &[u8] = br#"{
        "name": "External Test Family",
        "author": "Test",
        "themes": [
            {
                "name": "External Partial",
                "appearance": "dark",
                "directory_icons": {
                    "collapsed": "folders/folder.svg",
                    "expanded": "folders/folder_open.svg"
                },
                "file_icons": {
                    "default": { "path": "files/default.svg" },
                    "json": { "path": "files/json.svg" },
                    "rust": { "path": "files/rust.svg" },
                    "npm": { "path": "files/npm.svg" }
                }
            },
            {
                "name": "External Overrides",
                "appearance": "dark",
                "file_icons": {
                    "default": { "path": "files/default.svg" },
                    "custom": { "path": "files/custom.svg" },
                    "json": { "path": "files/json.svg" },
                    "rust": { "path": "files/rust.svg" }
                },
                "file_stems": {
                    "package.json": "custom"
                },
                "file_suffixes": {
                    "rs": "custom",
                    "json": "custom",
                    "ts": "rust"
                }
            }
        ]
    }"#;

    fn load_external_icon_themes() -> ThemeRegistry {
        let registry = ThemeRegistry::new(Box::new(()));
        registry
            .load_icon_theme(
                Path::new("external/icon_themes/theme.json"),
                Path::new("external/icons"),
                EXTERNAL_ICON_THEMES.to_vec(),
            )
            .expect("external icon theme fixture should load");
        registry
    }

    fn resolved_external_path(relative: &str) -> String {
        Path::new("external/icons")
            .join(relative)
            .to_string_lossy()
            .into_owned()
    }

    #[test]
    fn external_icon_theme_only_inherits_default_associations_for_defined_icons() {
        let registry = load_external_icon_themes();
        let theme = registry
            .get_icon_theme("External Partial")
            .expect("external theme should be registered");

        assert_eq!(theme.file_icons.len(), 4);
        assert_eq!(
            theme.file_icons["json"].path.as_ref(),
            resolved_external_path("files/json.svg")
        );
        assert_eq!(
            theme.directory_icons.collapsed.as_deref(),
            Some(resolved_external_path("folders/folder.svg").as_str())
        );

        assert_eq!(
            theme.file_stems.get("package.json").map(String::as_str),
            Some("npm")
        );
        for stem in ["pom.xml", "Makefile", "LICENSE", "tsconfig.json"] {
            assert!(
                !theme.file_stems.contains_key(stem),
                "default stem {stem:?} targets an icon the external theme does not define"
            );
        }
        assert_eq!(
            theme.file_suffixes.get("json").map(String::as_str),
            Some("json")
        );
        assert_eq!(
            theme.file_suffixes.get("jsonc").map(String::as_str),
            Some("json")
        );
        assert_eq!(
            theme.file_suffixes.get("rs").map(String::as_str),
            Some("rust")
        );
        for suffix in ["xml", "ps1", "properties", "pdf", "zip", "md"] {
            assert!(
                !theme.file_suffixes.contains_key(suffix),
                "default suffix {suffix:?} targets an icon the external theme does not define"
            );
        }
        assert_eq!(
            theme
                .file_stems
                .get("package.json")
                .and_then(|icon_key| theme.file_icons.get(icon_key))
                .map(|definition| definition.path.as_ref()),
            Some(resolved_external_path("files/npm.svg").as_str())
        );

        let generic_folder = resolved_external_path("folders/folder.svg");
        assert_eq!(
            theme
                .named_directory_icons
                .get("src")
                .and_then(|icons| icons.collapsed.as_ref())
                .map(SharedString::as_ref),
            Some(generic_folder.as_str()),
            "named folders should keep falling back to the external theme's own generic folder"
        );
    }

    #[test]
    fn external_icon_theme_mappings_override_inherited_defaults() {
        let registry = load_external_icon_themes();
        let theme = registry
            .get_icon_theme("External Overrides")
            .expect("external theme should be registered");

        assert_eq!(
            theme.file_stems.get("package.json").map(String::as_str),
            Some("custom")
        );
        assert_eq!(
            theme.file_suffixes.get("rs").map(String::as_str),
            Some("custom")
        );
        assert_eq!(
            theme.file_suffixes.get("json").map(String::as_str),
            Some("custom")
        );
        assert_eq!(
            theme.file_suffixes.get("ts").map(String::as_str),
            Some("rust")
        );
        assert_eq!(
            theme.file_suffixes.get("jsonc").map(String::as_str),
            Some("json")
        );
        assert!(!theme.file_stems.contains_key("pom.xml"));
        assert!(!theme.file_suffixes.contains_key("xml"));
    }
}
