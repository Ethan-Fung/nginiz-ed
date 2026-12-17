use std::sync::{Arc, LazyLock};

use collections::HashMap;
use gpui::SharedString;

use crate::Appearance;

/// An icon theme.
#[derive(Debug, PartialEq)]
pub struct IconTheme {
    /// The unique ID for the icon theme.
    pub id: String,
    /// The name of the icon theme.
    pub name: SharedString,
    /// The appearance of the icon theme (e.g., light or dark).
    pub appearance: Appearance,
    /// The icons used for directories.
    pub directory_icons: DirectoryIcons,
    /// The icons used for named directories.
    pub named_directory_icons: HashMap<String, DirectoryIcons>,
    /// The icons used for chevrons.
    pub chevron_icons: ChevronIcons,
    /// The mapping of file stems to their associated icon keys.
    pub file_stems: HashMap<String, String>,
    /// The mapping of file suffixes to their associated icon keys.
    pub file_suffixes: HashMap<String, String>,
    /// The mapping of icon keys to icon definitions.
    pub file_icons: HashMap<String, IconDefinition>,
}

/// The icons used for directories.
#[derive(Debug, PartialEq, Clone)]
pub struct DirectoryIcons {
    /// The path to the icon to use for a collapsed directory.
    pub collapsed: Option<SharedString>,
    /// The path to the icon to use for an expanded directory.
    pub expanded: Option<SharedString>,
}

/// The icons used for chevrons.
#[derive(Debug, PartialEq)]
pub struct ChevronIcons {
    /// The path to the icon to use for a collapsed chevron.
    pub collapsed: Option<SharedString>,
    /// The path to the icon to use for an expanded chevron.
    pub expanded: Option<SharedString>,
}

/// An icon definition.
#[derive(Debug, PartialEq)]
pub struct IconDefinition {
    /// The path to the icon file.
    pub path: SharedString,
}

const FILE_STEMS_BY_ICON_KEY: &[(&str, &[&str])] = &[
    ("docker", &["Containerfile", "Dockerfile", ".dockerignore"]),
    ("makefile", &["GNUmakefile", "Makefile", "makefile"]),
    ("license", &["COPYING", "LICENSE", "LICENCE"]),
    (
        "npm",
        &["package.json", "package-lock.json", "npm-shrinkwrap.json"],
    ),
    ("pnpm", &["pnpm-lock.yaml"]),
    ("yarn", &["yarn.lock"]),
    ("maven", &["pom.xml"]),
    (
        "gradle",
        &[
            "build.gradle",
            "build.gradle.kts",
            "settings.gradle",
            "settings.gradle.kts",
        ],
    ),
    ("tsconfig", &["tsconfig.json"]),
    ("javascript", &["jsconfig.json"]),
    (
        "vite",
        &[
            "vite.config.ts",
            "vite.config.mts",
            "vite.config.cts",
            "vite.config.js",
            "vite.config.mjs",
            "vite.config.cjs",
        ],
    ),
    ("ruby", &["Podfile"]),
    ("heroku", &["Procfile"]),
];

const FILE_SUFFIXES_BY_ICON_KEY: &[(&str, &[&str])] = &[
    ("archive", &["7z", "gz", "rar", "tar", "tgz", "zip"]),
    ("astro", &["astro"]),
    (
        "audio",
        &[
            "aac", "flac", "m4a", "mka", "mp3", "ogg", "opus", "wav", "wma", "wv",
        ],
    ),
    ("backup", &["bak"]),
    ("ballerina", &["bal"]),
    ("bicep", &["bicep"]),
    ("bun", &["lockb"]),
    ("c", &["c", "h"]),
    ("cairo", &["cairo"]),
    ("code", &["handlebars", "metadata", "rkt", "scm"]),
    ("coffeescript", &["coffee"]),
    (
        "cpp",
        &[
            "c++", "h++", "cc", "cpp", "cppm", "cxx", "hh", "hpp", "hxx", "inl", "ixx",
        ],
    ),
    ("crystal", &["cr", "ecr"]),
    ("csharp", &["cs"]),
    ("csproj", &["csproj"]),
    ("css", &["css", "pcss", "postcss"]),
    ("cue", &["cue"]),
    ("dart", &["dart"]),
    ("diff", &["diff"]),
    (
        "docker",
        &[
            "docker-compose.yml",
            "docker-compose.yaml",
            "compose.yml",
            "compose.yaml",
        ],
    ),
    (
        "document",
        &[
            "doc", "docx", "mdx", "odp", "ods", "odt", "ppt", "pptx", "rtf", "txt", "xls", "xlsx",
        ],
    ),
    ("editorconfig", &["editorconfig"]),
    ("elixir", &["eex", "ex", "exs", "heex", "leex", "neex"]),
    ("elm", &["elm"]),
    (
        "erlang",
        &[
            "Emakefile",
            "app.src",
            "erl",
            "escript",
            "hrl",
            "rebar.config",
            "xrl",
            "yrl",
        ],
    ),
    (
        "eslint",
        &[
            "eslint.config.cjs",
            "eslint.config.cts",
            "eslint.config.js",
            "eslint.config.mjs",
            "eslint.config.mts",
            "eslint.config.ts",
            "eslintrc",
            "eslintrc.js",
            "eslintrc.json",
        ],
    ),
    ("font", &["otf", "ttf", "woff", "woff2"]),
    ("fsharp", &["fs"]),
    ("fsproj", &["fsproj"]),
    ("gitlab", &["gitlab-ci.yml", "gitlab-ci.yaml"]),
    ("gleam", &["gleam"]),
    ("go", &["go", "mod", "work"]),
    ("graphql", &["gql", "graphql", "graphqls"]),
    ("haskell", &["hs"]),
    ("hcl", &["hcl"]),
    (
        "helm",
        &[
            "helmfile.yaml",
            "helmfile.yml",
            "Chart.yaml",
            "Chart.yml",
            "Chart.lock",
            "values.yaml",
            "values.yml",
            "requirements.yaml",
            "requirements.yml",
            "tpl",
        ],
    ),
    ("html", &["htm", "html"]),
    (
        "image",
        &[
            "avif", "bmp", "gif", "heic", "heif", "ico", "j2k", "jfif", "jp2", "jpeg", "jpg",
            "jxl", "png", "psd", "qoi", "svg", "tiff", "webp",
        ],
    ),
    ("ipynb", &["ipynb"]),
    ("java", &["java"]),
    ("javascript", &["cjs", "js", "mjs"]),
    ("json", &["json", "jsonc"]),
    ("julia", &["jl"]),
    ("kdl", &["kdl"]),
    ("kotlin", &["kt"]),
    ("lock", &["lock"]),
    ("log", &["log"]),
    ("lua", &["lua"]),
    ("luau", &["luau"]),
    ("markdown", &["markdown", "md"]),
    ("metal", &["metal"]),
    ("nim", &["nim", "nims", "nimble"]),
    ("nix", &["nix"]),
    ("ocaml", &["ml", "mli", "mlx"]),
    ("odin", &["odin"]),
    ("pdf", &["pdf"]),
    ("php", &["php"]),
    (
        "prettier",
        &[
            "prettier.config.cjs",
            "prettier.config.js",
            "prettier.config.mjs",
            "prettierignore",
            "prettierrc",
            "prettierrc.cjs",
            "prettierrc.js",
            "prettierrc.json",
            "prettierrc.json5",
            "prettierrc.mjs",
            "prettierrc.toml",
            "prettierrc.yaml",
            "prettierrc.yml",
        ],
    ),
    ("prisma", &["prisma"]),
    ("puppet", &["pp"]),
    ("python", &["py"]),
    ("r", &["r", "R"]),
    ("react", &["cjsx", "ctsx", "jsx", "mjsx", "mtsx", "tsx"]),
    ("roc", &["roc"]),
    ("ruby", &["rb"]),
    ("rust", &["rs"]),
    ("sass", &["sass", "scss"]),
    ("scala", &["scala", "sc"]),
    ("settings", &["conf", "ini"]),
    ("solidity", &["sol"]),
    (
        "storage",
        &[
            "accdb", "csv", "dat", "db", "dbf", "dll", "fmp", "fp7", "frm", "gdb", "ib", "ldf",
            "mdb", "mdf", "myd", "myi", "pdb", "psv", "RData", "rdata", "sav", "sdf", "sql",
            "sqlite", "ssv", "tsv",
        ],
    ),
    (
        "stylelint",
        &[
            "stylelint.config.cjs",
            "stylelint.config.js",
            "stylelint.config.mjs",
            "stylelintignore",
            "stylelintrc",
            "stylelintrc.cjs",
            "stylelintrc.js",
            "stylelintrc.json",
            "stylelintrc.mjs",
            "stylelintrc.yaml",
            "stylelintrc.yml",
        ],
    ),
    ("surrealql", &["surql"]),
    ("svelte", &["svelte"]),
    ("swift", &["swift"]),
    ("tcl", &["tcl"]),
    ("template", &["hbs"]),
    ("xml", &["plist", "wxs", "xml", "xsd", "xsl", "xslt"]),
    ("powershell", &["bat", "cmd", "ps1", "psd1", "psm1"]),
    ("properties", &["properties"]),
    (
        "terminal",
        &[
            "bash",
            "bash_aliases",
            "bash_login",
            "bash_logout",
            "bash_profile",
            "bashrc",
            "brushrc",
            "fish",
            "nu",
            "profile",
            "sh",
            "zlogin",
            "zlogout",
            "zprofile",
            "zsh",
            "zsh_aliases",
            "zsh_histfile",
            "zsh_history",
            "zshenv",
            "zshrc",
        ],
    ),
    ("terraform", &["tf", "tfvars"]),
    ("toml", &["toml"]),
    ("typescript", &["cts", "mts", "ts"]),
    ("v", &["v", "vsh", "vv"]),
    (
        "vcs",
        &[
            "COMMIT_EDITMSG",
            "EDIT_DESCRIPTION",
            "MERGE_MSG",
            "NOTES_EDITMSG",
            "TAG_EDITMSG",
            "gitattributes",
            "gitignore",
            "gitkeep",
            "gitmodules",
        ],
    ),
    ("vbproj", &["vbproj"]),
    ("video", &["avi", "m4v", "mkv", "mov", "mp4", "webm", "wmv"]),
    ("vs_sln", &["sln"]),
    ("vs_suo", &["suo"]),
    ("vue", &["vue"]),
    ("vyper", &["vy", "vyi"]),
    ("wgsl", &["wgsl"]),
    ("yaml", &["yaml", "yml"]),
    ("zig", &["zig"]),
];

/// A mapping of a file type identifier to its corresponding icon.
const FILE_ICONS: &[(&str, &str)] = &[
    ("archive", "icons/color/file_icons/archive.svg"),
    ("astro", "icons/color/file_icons/astro.svg"),
    ("audio", "icons/color/file_icons/audio.svg"),
    ("ballerina", "icons/color/file_icons/ballerina.svg"),
    ("backup", "icons/color/file_icons/archive.svg"),
    ("bicep", "icons/color/file_icons/bicep.svg"),
    ("bun", "icons/color/file_icons/bun.svg"),
    ("c", "icons/color/file_icons/c.svg"),
    ("cairo", "icons/color/file_icons/cairo.svg"),
    ("code", "icons/color/file_icons/default.svg"),
    ("coffeescript", "icons/color/file_icons/coffeescript.svg"),
    ("cpp", "icons/color/file_icons/cpp.svg"),
    ("crystal", "icons/color/file_icons/crystal.svg"),
    ("csharp", "icons/color/file_icons/csharp.svg"),
    ("csproj", "icons/color/file_icons/visualstudio.svg"),
    ("css", "icons/color/file_icons/css.svg"),
    ("cue", "icons/color/file_icons/cue.svg"),
    ("dart", "icons/color/file_icons/dart.svg"),
    ("default", "icons/color/file_icons/default.svg"),
    ("diff", "icons/color/file_icons/diff.svg"),
    ("docker", "icons/color/file_icons/docker.svg"),
    ("document", "icons/color/file_icons/default.svg"),
    ("editorconfig", "icons/color/file_icons/editorconfig.svg"),
    ("elixir", "icons/color/file_icons/elixir.svg"),
    ("elm", "icons/color/file_icons/elm.svg"),
    ("erlang", "icons/color/file_icons/erlang.svg"),
    ("eslint", "icons/color/file_icons/eslint.svg"),
    ("font", "icons/color/file_icons/font.svg"),
    ("fsharp", "icons/color/file_icons/fsharp.svg"),
    ("fsproj", "icons/color/file_icons/visualstudio.svg"),
    ("git", "icons/color/file_icons/git.svg"),
    ("gitlab", "icons/color/file_icons/gitlab.svg"),
    ("gleam", "icons/color/file_icons/gleam.svg"),
    ("go", "icons/color/file_icons/go.svg"),
    ("gradle", "icons/color/file_icons/gradle.svg"),
    ("graphql", "icons/color/file_icons/graphql.svg"),
    ("haskell", "icons/color/file_icons/haskell.svg"),
    ("hcl", "icons/color/file_icons/hcl.svg"),
    ("helm", "icons/color/file_icons/helm.svg"),
    ("heroku", "icons/color/file_icons/heroku.svg"),
    ("html", "icons/color/file_icons/html.svg"),
    ("image", "icons/color/file_icons/image.svg"),
    ("ipynb", "icons/color/file_icons/jupyter.svg"),
    ("java", "icons/color/file_icons/java.svg"),
    ("javascript", "icons/color/file_icons/javascript.svg"),
    ("json", "icons/color/file_icons/json.svg"),
    ("julia", "icons/color/file_icons/julia.svg"),
    ("kdl", "icons/color/file_icons/default.svg"),
    ("kotlin", "icons/color/file_icons/kotlin.svg"),
    ("license", "icons/color/file_icons/license.svg"),
    ("lock", "icons/color/file_icons/lock.svg"),
    ("log", "icons/color/file_icons/log.svg"),
    ("lua", "icons/color/file_icons/lua.svg"),
    ("luau", "icons/color/file_icons/luau.svg"),
    ("makefile", "icons/color/file_icons/makefile.svg"),
    ("markdown", "icons/color/file_icons/markdown.svg"),
    ("maven", "icons/color/file_icons/maven.svg"),
    ("metal", "icons/color/file_icons/default.svg"),
    ("nim", "icons/color/file_icons/nim.svg"),
    ("nix", "icons/color/file_icons/nix.svg"),
    ("npm", "icons/color/file_icons/npm.svg"),
    ("ocaml", "icons/color/file_icons/ocaml.svg"),
    ("odin", "icons/color/file_icons/odin.svg"),
    ("phoenix", "icons/color/file_icons/default.svg"),
    ("php", "icons/color/file_icons/php.svg"),
    ("pdf", "icons/color/file_icons/pdf.svg"),
    ("pnpm", "icons/color/file_icons/pnpm.svg"),
    ("powershell", "icons/color/file_icons/powershell.svg"),
    ("prettier", "icons/color/file_icons/prettier.svg"),
    ("prisma", "icons/color/file_icons/prisma.svg"),
    ("properties", "icons/color/file_icons/properties.svg"),
    ("puppet", "icons/color/file_icons/puppet.svg"),
    ("python", "icons/color/file_icons/python.svg"),
    ("r", "icons/color/file_icons/r.svg"),
    ("react", "icons/color/file_icons/react.svg"),
    ("roc", "icons/color/file_icons/default.svg"),
    ("ruby", "icons/color/file_icons/ruby.svg"),
    ("rust", "icons/color/file_icons/rust.svg"),
    ("sass", "icons/color/file_icons/sass.svg"),
    ("scala", "icons/color/file_icons/scala.svg"),
    ("settings", "icons/color/file_icons/settings.svg"),
    ("solidity", "icons/color/file_icons/solidity.svg"),
    ("storage", "icons/color/file_icons/storage.svg"),
    ("stylelint", "icons/color/file_icons/stylelint.svg"),
    ("surrealql", "icons/color/file_icons/default.svg"),
    ("svelte", "icons/color/file_icons/svelte.svg"),
    ("swift", "icons/color/file_icons/swift.svg"),
    ("tcl", "icons/color/file_icons/tcl.svg"),
    ("template", "icons/color/file_icons/html.svg"),
    ("terminal", "icons/color/file_icons/console.svg"),
    ("terraform", "icons/color/file_icons/terraform.svg"),
    ("toml", "icons/color/file_icons/toml.svg"),
    ("tsconfig", "icons/color/file_icons/tsconfig.svg"),
    ("typescript", "icons/color/file_icons/typescript.svg"),
    ("v", "icons/color/file_icons/default.svg"),
    ("vbproj", "icons/color/file_icons/visualstudio.svg"),
    ("vcs", "icons/color/file_icons/git.svg"),
    ("video", "icons/color/file_icons/default.svg"),
    ("visualstudio", "icons/color/file_icons/visualstudio.svg"),
    ("vite", "icons/color/file_icons/vite.svg"),
    ("vs_sln", "icons/color/file_icons/visualstudio.svg"),
    ("vs_suo", "icons/color/file_icons/visualstudio.svg"),
    ("vue", "icons/color/file_icons/vue.svg"),
    ("vyper", "icons/color/file_icons/default.svg"),
    ("wgsl", "icons/color/file_icons/default.svg"),
    ("xml", "icons/color/file_icons/xml.svg"),
    ("yaml", "icons/color/file_icons/yaml.svg"),
    ("yarn", "icons/color/file_icons/yarn.svg"),
    ("zig", "icons/color/file_icons/zig.svg"),
];

/// Returns a mapping of file associations to icon keys.
fn icon_keys_by_association(
    associations_by_icon_key: &[(&str, &[&str])],
) -> HashMap<String, String> {
    let mut icon_keys_by_association = HashMap::default();
    for (icon_key, associations) in associations_by_icon_key {
        for association in *associations {
            icon_keys_by_association.insert(association.to_string(), icon_key.to_string());
        }
    }

    icon_keys_by_association
}

/// The name of the default icon theme.
pub const DEFAULT_ICON_THEME_NAME: &str = "IntelliJ Icons";

const NAMED_DIRECTORIES: &[(&str, &[&str])] = &[
    ("src", &["src"]),
    ("core", &["core"]),
    ("test", &["tests", "test", "__tests__", "spec", "specs"]),
    ("scripts", &["scripts", "script"]),
    ("tools", &["tools"]),
    ("docs", &["docs", "doc"]),
    ("examples", &["examples", "example"]),
    ("config", &["config", "configs", ".config"]),
    ("public", &["public"]),
    ("components", &["components", "component"]),
    ("views", &["views", "pages"]),
    ("layout", &["layout", "layouts"]),
    ("api", &["api"]),
    ("server", &["server"]),
    ("client", &["client", "frontend"]),
    ("node", &["node_modules"]),
    ("utils", &["utils", "util", "helpers", "helper"]),
    ("lib", &["lib", "libs"]),
    ("hooks", &["hooks", "composables"]),
    ("store", &["store", "stores"]),
    ("resource", &["resources", "resource"]),
    ("images", &["assets", "images", "img"]),
    ("css", &["styles", "css", "scss"]),
    ("i18n", &["i18n", "locales", "locale"]),
    ("proto", &["proto", "protos"]),
    ("temp", &["temp", "tmp", ".tmp"]),
    ("dist", &["dist"]),
    ("github", &[".github"]),
    ("git", &[".git"]),
    ("typescript", &["typescript", "ts"]),
    ("javascript", &["javascript", "js"]),
    ("python", &["python"]),
    ("java", &["java"]),
    ("rust", &["rust"]),
    ("go", &["go"]),
];

fn named_directory_icons() -> HashMap<String, DirectoryIcons> {
    let mut icons = HashMap::default();
    for (_, directory_names) in NAMED_DIRECTORIES {
        for directory_name in *directory_names {
            icons.insert(
                (*directory_name).to_string(),
                DirectoryIcons {
                    collapsed: Some("icons/folder.svg".into()),
                    expanded: Some("icons/folder_expanded.svg".into()),
                },
            );
        }
    }
    icons
}

static DEFAULT_ICON_THEME: LazyLock<Arc<IconTheme>> = LazyLock::new(|| {
    Arc::new(IconTheme {
        id: "intellij".into(),
        name: DEFAULT_ICON_THEME_NAME.into(),
        appearance: Appearance::Dark,
        directory_icons: DirectoryIcons {
            collapsed: Some("icons/folder.svg".into()),
            expanded: Some("icons/folder_expanded.svg".into()),
        },
        named_directory_icons: named_directory_icons(),
        chevron_icons: ChevronIcons {
            collapsed: Some("icons/chevron_right.svg".into()),
            expanded: Some("icons/chevron_down.svg".into()),
        },
        file_stems: icon_keys_by_association(FILE_STEMS_BY_ICON_KEY),
        file_suffixes: icon_keys_by_association(FILE_SUFFIXES_BY_ICON_KEY),
        file_icons: HashMap::from_iter(FILE_ICONS.iter().map(|(ty, path)| {
            (
                ty.to_string(),
                IconDefinition {
                    path: (*path).into(),
                },
            )
        })),
    })
});

/// Returns the default icon theme.
pub fn default_icon_theme() -> Arc<IconTheme> {
    DEFAULT_ICON_THEME.clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn default_icon_theme_assets_exist_and_use_site_maps() {
        let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let theme = default_icon_theme();
        let mut tinted_paths = Vec::new();
        if let Some(path) = &theme.directory_icons.collapsed {
            tinted_paths.push(path.clone());
        }
        if let Some(path) = &theme.directory_icons.expanded {
            tinted_paths.push(path.clone());
        }
        for directories in theme.named_directory_icons.values() {
            if let Some(path) = &directories.collapsed {
                tinted_paths.push(path.clone());
            }
            if let Some(path) = &directories.expanded {
                tinted_paths.push(path.clone());
            }
        }
        if let Some(path) = &theme.chevron_icons.collapsed {
            tinted_paths.push(path.clone());
        }
        if let Some(path) = &theme.chevron_icons.expanded {
            tinted_paths.push(path.clone());
        }
        for path in tinted_paths {
            assert!(
                path.starts_with("icons/") && !path.starts_with("icons/color/"),
                "folders and chevrons should use tinted site icons, got {path}"
            );
            let asset = assets.join(path.as_ref());
            let contents = std::fs::read_to_string(&asset)
                .unwrap_or_else(|error| panic!("failed to read {asset:?}: {error}"));
            assert!(contents.contains("<svg"), "{asset:?} is not an SVG asset");
        }

        let mut colored_paths = Vec::new();
        for definition in theme.file_icons.values() {
            colored_paths.push(definition.path.clone());
        }
        for path in colored_paths {
            assert!(
                path.starts_with("icons/color/"),
                "file type icons should use the polychrome site channel, got {path}"
            );
            let asset = assets.join(path.as_ref());
            let contents = std::fs::read_to_string(&asset)
                .unwrap_or_else(|error| panic!("failed to read {asset:?}: {error}"));
            assert!(contents.contains("<svg"), "{asset:?} is not an SVG asset");
        }
        assert_eq!(theme.name.as_ref(), "IntelliJ Icons");
        assert_eq!(theme.id, "intellij");
        assert!(theme.file_icons.contains_key("default"));
        assert!(theme.file_icons.contains_key("npm"));
        assert!(theme.file_icons.contains_key("powershell"));
        assert!(theme.named_directory_icons.contains_key("src"));
        assert!(theme.named_directory_icons.contains_key("tests"));
    }

    #[test]
    fn default_icon_theme_associations_resolve_to_defined_icons() {
        let theme = default_icon_theme();
        let mut seen = std::collections::HashSet::new();
        for (key, path) in FILE_ICONS {
            assert!(seen.insert(*key), "duplicate file icon key: {key}");
            assert!(path.starts_with("icons/color/file_icons/"));
        }
        for (key, _) in FILE_STEMS_BY_ICON_KEY
            .iter()
            .chain(FILE_SUFFIXES_BY_ICON_KEY.iter())
        {
            assert!(
                theme.file_icons.contains_key(*key),
                "association references missing file icon key: {key}"
            );
        }
    }
}
