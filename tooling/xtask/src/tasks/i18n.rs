use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result, bail};
use clap::{Args, Subcommand};
use serde::Deserialize;

const RESOURCE_PATH: &str = "crates/i18n/locales/zh-CN.json";
const ALLOWLIST_PATH: &str = "crates/i18n/i18n-allowlist.toml";

const KEY_SEPARATOR: char = '\u{1f}';

#[derive(Subcommand)]
pub enum I18nCommand {
    /// Prints the translation keys found in source files.
    Extract(ExtractArgs),
    /// Checks key completeness, placeholders, duplicates, untranslated entries,
    /// unused keys, and hardcoded user-visible strings.
    Check(CheckArgs),
}

#[derive(Args)]
pub struct ExtractArgs {
    /// Repo-relative files or directories to scan. Defaults to `crates`.
    #[arg(long, value_delimiter = ',')]
    only: Vec<String>,
}

#[derive(Args)]
pub struct CheckArgs {
    /// Repo-relative files or directories to scan. Defaults to `crates`.
    #[arg(long, value_delimiter = ',')]
    only: Vec<String>,
    /// Also fail on duplicate resource keys, unused resource keys, and
    /// hardcoded user-visible strings in the scanned paths.
    #[arg(long)]
    strict: bool,
}

pub fn run_i18n(command: I18nCommand) -> Result<()> {
    match command {
        I18nCommand::Extract(args) => run_extract(args),
        I18nCommand::Check(args) => run_check(args),
    }
}

#[derive(Default, Deserialize)]
struct Allowlist {
    #[serde(default)]
    untranslated: Vec<String>,
    /// Resource namespaces whose keys are looked up at runtime and therefore
    /// cannot be discovered by scanning `tr!` call sites.
    #[serde(default)]
    exempt_namespaces: Vec<String>,
    /// Exact source strings that are user-visible but intentionally not
    /// translated (for example product names or values that must stay as-is).
    #[serde(default)]
    hardcoded: Vec<String>,
    /// Files whose hardcoded-string findings are intentionally ignored.
    #[serde(default)]
    hardcoded_files: Vec<String>,
    /// Files that feed user-visible strings into a namespace at runtime.
    #[serde(default)]
    dynamic_files: Vec<String>,
}

fn run_extract(args: ExtractArgs) -> Result<()> {
    let paths = selected_paths(&args.only);
    let keys = extract_keys(&paths)?;

    for (key, files) in keys {
        println!("{key}\t{}", files.join(", "));
    }

    Ok(())
}

fn run_check(args: CheckArgs) -> Result<()> {
    let paths = selected_paths(&args.only);
    let keys = extract_keys(&paths)?;
    let allowlist = load_allowlist()?;
    let dynamic_keys = extract_dynamic_keys(&allowlist)?;
    let resource = load_resource()?;
    let duplicates = find_duplicate_keys()?;
    let allowed_untranslated: HashSet<&str> =
        allowlist.untranslated.iter().map(String::as_str).collect();

    let mut missing = Vec::new();
    let mut untranslated = Vec::new();
    let mut placeholder_mismatches = Vec::new();

    for (key, files) in keys.iter().chain(dynamic_keys.iter()) {
        let Some(value) = resource.get(key) else {
            missing.push(format!("{key} ({})", files.join(", ")));
            continue;
        };

        if value.trim().is_empty() {
            missing.push(format!("{key} (empty translation)"));
            continue;
        }

        let source = key.rsplit(KEY_SEPARATOR).next().unwrap_or(key);
        if value == source && !allowed_untranslated.contains(source) {
            untranslated.push(format!("{key} -> {value}"));
        }

        let source_placeholders = placeholders(source);
        let translated_placeholders = placeholders(value);
        if source_placeholders != translated_placeholders {
            placeholder_mismatches.push(format!(
                "{key}: source {:?}, translation {:?}",
                source_placeholders, translated_placeholders
            ));
        }
    }

    let unused = if args.strict && args.only.is_empty() {
        find_unused_keys(&resource, &keys, &dynamic_keys, &allowlist)
    } else {
        if args.strict {
            eprintln!("note: unused-key check only runs on a full-repository scan");
        }
        Vec::new()
    };
    let hardcoded = if args.strict {
        find_hardcoded_strings(&paths, &allowlist)?
    } else {
        Vec::new()
    };

    report("missing keys", &missing);
    report("untranslated keys", &untranslated);
    report("placeholder mismatches", &placeholder_mismatches);
    report("duplicate resource keys", &duplicates);
    report("unused resource keys", &unused);
    report("hardcoded user-visible strings", &hardcoded);

    if missing.is_empty()
        && untranslated.is_empty()
        && placeholder_mismatches.is_empty()
        && duplicates.is_empty()
        && unused.is_empty()
        && hardcoded.is_empty()
    {
        println!("i18n check passed: {} keys scanned", keys.len() + dynamic_keys.len());
        Ok(())
    } else {
        bail!(
            "i18n check failed: {} missing, {} untranslated, {} placeholder mismatches, {} duplicate, {} unused, {} hardcoded",
            missing.len(),
            untranslated.len(),
            placeholder_mismatches.len(),
            duplicates.len(),
            unused.len(),
            hardcoded.len()
        )
    }
}

fn report(heading: &str, entries: &[String]) {
    if entries.is_empty() {
        return;
    }

    eprintln!("{heading} ({}):", entries.len());
    for entry in entries.iter().take(2000) {
        eprintln!("  {entry}");
    }
    if entries.len() > 2000 {
        eprintln!("  … and {} more", entries.len() - 2000);
    }
}

fn selected_paths(only: &[String]) -> Vec<PathBuf> {
    if only.is_empty() {
        vec![PathBuf::from("crates")]
    } else {
        only.iter().map(PathBuf::from).collect()
    }
}

fn extract_keys(paths: &[PathBuf]) -> Result<BTreeMap<String, Vec<String>>> {
    let mut keys: BTreeMap<String, Vec<String>> = BTreeMap::new();

    for path in paths {
        for file in rust_files(path)? {
            let source = fs::read_to_string(&file)
                .with_context(|| format!("failed to read {}", file.display()))?;
            let display = file.display().to_string();

            for key in key_matches(&source) {
                keys.entry(key).or_default().push(display.clone());
            }
        }
    }

    Ok(keys)
}

fn rust_files(path: &Path) -> Result<Vec<PathBuf>> {
    if path.is_file() {
        return Ok(if path.extension().is_some_and(|extension| extension == "rs") {
            vec![path.to_path_buf()]
        } else {
            Vec::new()
        });
    }

    if !path.is_dir() {
        bail!("i18n source path does not exist: {}", path.display());
    }

    let mut files = Vec::new();
    for entry in fs::read_dir(path)
        .with_context(|| format!("failed to read directory {}", path.display()))?
    {
        let entry = entry?;
        let entry_path = entry.path();
        if entry_path.is_dir() {
            files.extend(rust_files(&entry_path)?);
        } else if entry_path
            .extension()
            .is_some_and(|extension| extension == "rs")
        {
            files.push(entry_path);
        }
    }

    Ok(files)
}

fn key_matches(source: &str) -> Vec<String> {
    let context_tr = regex::Regex::new(
        r#"\btr!\(\s*ctxt\s*=\s*"((?:[^"\\]|\\.)*)"\s*,\s*"((?:[^"\\]|\\.)*)""#,
    )
    .expect("valid context tr regex");
    let context_trc = regex::Regex::new(
        r#"\btrc!\(\s*"((?:[^"\\]|\\.)*)"\s*,\s*"((?:[^"\\]|\\.)*)""#,
    )
    .expect("valid trc regex");
    let plain_tr =
        regex::Regex::new(r#"\btr!\(\s*"((?:[^"\\]|\\.)*)""#).expect("valid tr regex");

    let mut keys = Vec::new();
    for captures in context_tr.captures_iter(source) {
        keys.push(format!(
            "{}{KEY_SEPARATOR}{}",
            unescape_rust_literal(&captures[1]),
            unescape_rust_literal(&captures[2])
        ));
    }
    for captures in context_trc.captures_iter(source) {
        keys.push(format!(
            "{}{KEY_SEPARATOR}{}",
            unescape_rust_literal(&captures[1]),
            unescape_rust_literal(&captures[2])
        ));
    }
    for captures in plain_tr.captures_iter(source) {
        keys.push(unescape_rust_literal(&captures[1]));
    }

    keys
}

/// Keys that reach a namespace through data structures instead of `tr!` calls.
///
/// Settings pages keep their English titles and descriptions in `page_data.rs`
/// and pass them to `tr_dyn_in("settings", ...)`. The strict unused-key check
/// must count those strings as used, otherwise every settings translation would
/// be reported as dead weight.
fn extract_dynamic_keys(allowlist: &Allowlist) -> Result<BTreeMap<String, Vec<String>>> {
    let mut keys: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let title_pattern = regex::Regex::new(
        r#"(?m)(?:title|description):\s*"((?:[^"\\]|\\.)*)""#,
    )
    .expect("valid dynamic title regex");
    let section_pattern =
        regex::Regex::new(r#"SectionHeader\("((?:[^"\\]|\\.)*)"\)"#).expect("valid section regex");

    for path in &allowlist.dynamic_files {
        let source = fs::read_to_string(path)
            .with_context(|| format!("failed to read dynamic source {path}"))?;
        for captures in title_pattern.captures_iter(&source) {
            insert_dynamic_key(&mut keys, path, &captures[1]);
        }
        for captures in section_pattern.captures_iter(&source) {
            insert_dynamic_key(&mut keys, path, &captures[1]);
        }
    }

    Ok(keys)
}

fn insert_dynamic_key(keys: &mut BTreeMap<String, Vec<String>>, path: &str, escaped: &str) {
    let source = unescape_rust_literal(escaped);
    if source.trim().is_empty() {
        return;
    }
    let key = format!("settings{KEY_SEPARATOR}{source}");
    keys.entry(key).or_default().push(path.to_owned());
}

fn find_unused_keys(
    resource: &HashMap<String, String>,
    keys: &BTreeMap<String, Vec<String>>,
    dynamic_keys: &BTreeMap<String, Vec<String>>,
    allowlist: &Allowlist,
) -> Vec<String> {
    let exempt: HashSet<&str> = allowlist
        .exempt_namespaces
        .iter()
        .map(String::as_str)
        .collect();
    let mut used: HashSet<&str> = keys.keys().map(String::as_str).collect();
    used.extend(dynamic_keys.keys().map(String::as_str));

    let mut unused: Vec<String> = resource
        .keys()
        .filter(|key| {
            let namespace = key.split(KEY_SEPARATOR).next().unwrap_or(key);
            !exempt.contains(namespace)
        })
        .filter(|key| !used.contains(key.as_str()))
        .cloned()
        .collect();
    unused.sort();
    unused
}

fn find_duplicate_keys() -> Result<Vec<String>> {
    let source = fs::read_to_string(RESOURCE_PATH)
        .with_context(|| format!("failed to read {RESOURCE_PATH}"))?;
    let namespace_pattern =
        regex::Regex::new(r#"(?m)^  "((?:[^"\\]|\\.)*)": \{"#).expect("valid namespace regex");
    let entry_pattern =
        regex::Regex::new(r#"(?m)^    "((?:[^"\\]|\\.)*)": "#).expect("valid entry regex");

    let mut namespace = None;
    let mut seen: HashMap<Option<String>, HashSet<String>> = HashMap::new();
    let mut duplicates = Vec::new();

    for line in source.lines() {
        if let Some(captures) = namespace_pattern.captures(line) {
            namespace = Some(unescape_json_string(&captures[1]));
            continue;
        }

        let Some(captures) = entry_pattern.captures(line) else {
            continue;
        };
        let key = unescape_json_string(&captures[1]);
        if !seen.entry(namespace.clone()).or_default().insert(key.clone()) {
            let owner = namespace.as_deref().unwrap_or("$common");
            duplicates.push(format!("{owner}.{key}"));
        }
    }

    Ok(duplicates)
}

fn find_hardcoded_strings(paths: &[PathBuf], allowlist: &Allowlist) -> Result<Vec<String>> {
    let allowed: HashSet<&str> = allowlist.hardcoded.iter().map(String::as_str).collect();
    let ignored_files: HashSet<&str> = allowlist
        .hardcoded_files
        .iter()
        .map(String::as_str)
        .collect();
    let patterns = hardcoded_patterns();
    let mut findings = Vec::new();

    for path in paths {
        for file in rust_files(path)? {
            let display = file.display().to_string().replace('\\', "/");
            if ignored_files.contains(display.as_str()) {
                continue;
            }
            // Test fixtures, integration tests, and examples are not shipped UI
            // code; their literals are assertions or sample data.
            if display.contains("/tests/")
                || display.contains("/fixtures/")
                || display.contains("/examples/")
                || display.ends_with("_tests.rs")
                || display.ends_with("_test.rs")
            {
                continue;
            }
            let source = fs::read_to_string(&file)
                .with_context(|| format!("failed to read {}", file.display()))?;
            let test_ranges = test_module_ranges(&source);
            let mut reported: HashSet<(usize, String)> = HashSet::new();
            for pattern in &patterns {
                // Scan the whole file rather than line by line: menu builders
                // routinely put the label on the line after `entry(`/`action(`,
                // and a per-line scan silently accepts those literals.
                for captures in pattern.captures_iter(&source) {
                    let literal = unescape_rust_literal(&captures[1]);
                    if !needs_translation(&literal) || allowed.contains(literal.as_str()) {
                        continue;
                    }
                    let match_start = captures
                        .get(0)
                        .map(|whole| whole.start())
                        .unwrap_or_else(|| captures.get(1).map(|m| m.start()).unwrap_or(0));
                    let line_number = source[..match_start].matches('\n').count() + 1;
                    let line_start = source[..match_start].rfind('\n').map_or(0, |i| i + 1);
                    let line_end = source[match_start..]
                        .find('\n')
                        .map_or(source.len(), |i| match_start + i);
                    if source[line_start..line_end].trim_start().starts_with("//") {
                        continue;
                    }
                    // Test-only modules and helpers carry fixture strings, not
                    // shipped UI copy.
                    if test_ranges
                        .iter()
                        .any(|(start, end)| *start <= match_start && match_start <= *end)
                    {
                        continue;
                    }
                    if reported.insert((line_number, literal.clone())) {
                        findings.push(format!("{display}:{line_number} `{literal}`"));
                    }
                }
            }
        }
    }

    Ok(findings)
}

/// Byte ranges covered by `#[cfg(test)]` items.
///
/// Test-only modules and helpers carry fixture strings rather than shipped UI
/// copy, so the hardcoded scan skips them.
fn test_module_ranges(source: &str) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    for marker in source.match_indices("#[cfg(test)]") {
        let Some(brace_offset) = source[marker.0..].find('{') else {
            continue;
        };
        // `#[cfg(test)] use ...;` and similar items have no block; without this
        // guard the next unrelated `{` would extend the range over real code.
        if source[marker.0..marker.0 + brace_offset].contains(';') {
            continue;
        }
        let brace = marker.0 + brace_offset;
        let mut depth = 0usize;
        for (offset, character) in source[brace..].char_indices() {
            match character {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        ranges.push((marker.0, brace + offset));
                        break;
                    }
                }
                _ => {}
            }
        }
    }
    ranges
}

fn hardcoded_patterns() -> Vec<regex::Regex> {
    [
        r#"Label::new\(\s*"((?:[^"\\]|\\.)*)""#,
        r#"Tooltip::(?:text|new)\(\s*"((?:[^"\\]|\\.)*)""#,
        r#"Tooltip::with_meta\(\s*"((?:[^"\\]|\\.)*)""#,
        r#"MenuItem::action\(\s*"((?:[^"\\]|\\.)*)""#,
        r#"ContextMenuEntry::new\(\s*"((?:[^"\\]|\\.)*)""#,
        r#"(?:^|[^A-Za-z_])Menu::new\(\s*"((?:[^"\\]|\\.)*)""#,
        r#"\.label\(\s*"((?:[^"\\]|\\.)*)"\)"#,
        r#"\.header\(\s*"((?:[^"\\]|\\.)*)"\)"#,
        r#"\.placeholder\(\s*"((?:[^"\\]|\\.)*)"\)"#,
        r#"\.aria_label\(\s*"((?:[^"\\]|\\.)*)"\)"#,
        r#"Button::new\(\s*"(?:[^"\\]|\\.)*"\s*,\s*"((?:[^"\\]|\\.)*)""#,
        r#"\.entry\(\s*"((?:[^"\\]|\\.)*)""#,
        r#"\.entry_with_end_slot(?:_on_hover)?\(\s*"((?:[^"\\]|\\.)*)""#,
        r#"\.toggleable_entry(?:_disabled_when)?\(\s*"((?:[^"\\]|\\.)*)""#,
        r#"\.action\(\s*"((?:[^"\\]|\\.)*)""#,
        r#"\.action_disabled_when\([^,]*,\s*"((?:[^"\\]|\\.)*)""#,
        r#"\.submenu(?:_with_icon)?\(\s*"((?:[^"\\]|\\.)*)""#,
        r#"Tooltip::for_action(?:_with_meta)?\(\s*"((?:[^"\\]|\\.)*)""#,
        r#"\.tooltip_label\(\s*"((?:[^"\\]|\\.)*)"\)"#,
        r#"Button::new\(\s*\([^)]*\)\s*,\s*"((?:[^"\\]|\\.)*)""#,
    ]
    .iter()
    .map(|pattern| regex::Regex::new(pattern).expect("valid hardcoded pattern"))
    .collect()
}

/// Product names, bare punctuation, and identifiers do not need a translation
/// entry even when they reach a user-visible label.
fn needs_translation(literal: &str) -> bool {
    let trimmed = literal.trim();
    if trimmed.is_empty() {
        return false;
    }
    if !trimmed.chars().any(|character| character.is_ascii_alphabetic()) {
        return false;
    }
    if trimmed.len() <= 4 && trimmed.chars().all(|character| character.is_ascii_uppercase())
    {
        return false;
    }
    true
}

fn load_resource() -> Result<HashMap<String, String>> {
    let source = fs::read_to_string(RESOURCE_PATH)
        .with_context(|| format!("failed to read {RESOURCE_PATH}"))?;
    let value: serde_json::Value =
        serde_json::from_str(&source).context("failed to parse zh-CN.json")?;
    let object = value
        .as_object()
        .context("zh-CN.json root must be an object")?;

    let mut resource = HashMap::new();
    for (namespace, entries) in object {
        let entries = entries
            .as_object()
            .with_context(|| format!("namespace `{namespace}` must be an object"))?;
        for (key, value) in entries {
            let value = value
                .as_str()
                .with_context(|| format!("entry `{namespace}.{key}` must be a string"))?;
            let full_key = if namespace == "$common" {
                key.clone()
            } else {
                format!("{namespace}{KEY_SEPARATOR}{key}")
            };
            resource.insert(full_key, value.to_owned());
        }
    }

    Ok(resource)
}

fn load_allowlist() -> Result<Allowlist> {
    if !Path::new(ALLOWLIST_PATH).exists() {
        return Ok(Allowlist::default());
    }

    let source = fs::read_to_string(ALLOWLIST_PATH)
        .with_context(|| format!("failed to read {ALLOWLIST_PATH}"))?;
    toml::from_str(&source).with_context(|| format!("failed to parse {ALLOWLIST_PATH}"))
}

fn placeholders(value: &str) -> HashSet<&str> {
    let regex = regex::Regex::new(r"\{([A-Za-z_][A-Za-z0-9_]*)\}").expect("valid placeholder regex");
    regex
        .captures_iter(value)
        .map(|captures| captures.get(1).expect("capture group exists").as_str())
        .collect()
}

fn unescape_rust_literal(value: &str) -> String {
    let mut result = String::with_capacity(value.len());
    let mut characters = value.char_indices().peekable();
    while let Some((_, character)) = characters.next() {
        if character != '\\' {
            // Rust normalizes a source CRLF to a single newline inside string
            // literals; matching that keeps resource keys stable across
            // checkouts with different line endings.
            if character == '\r' {
                continue;
            }
            result.push(character);
            continue;
        }

        match characters.next().map(|(_, ch)| ch) {
            Some('n') => result.push('\n'),
            // A backslash followed by a newline (optionally CRLF) strips the
            // newline and the next line's leading whitespace, so the resource
            // key matches the string users actually see.
            Some('\n') => {
                while let Some((_, ch)) = characters.peek().copied() {
                    if ch == ' ' || ch == '\t' {
                        characters.next();
                    } else {
                        break;
                    }
                }
            }
            Some('\r') => {
                if characters.peek().map(|(_, ch)| *ch) == Some('\n') {
                    characters.next();
                }
                while let Some((_, ch)) = characters.peek().copied() {
                    if ch == ' ' || ch == '\t' {
                        characters.next();
                    } else {
                        break;
                    }
                }
            }
            Some('t') => result.push('\t'),
            Some('r') => result.push('\r'),
            Some('0') => result.push('\0'),
            Some('\\') => result.push('\\'),
            Some('"') => result.push('"'),
            Some('\'') => result.push('\''),
            Some('u') => {
                let mut digits = String::new();
                if characters.next().map(|(_, ch)| ch) == Some('{') {
                    while let Some((_, ch)) = characters.peek().copied() {
                        characters.next();
                        if ch == '}' {
                            break;
                        }
                        digits.push(ch);
                    }
                    match u32::from_str_radix(&digits, 16)
                        .ok()
                        .and_then(char::from_u32)
                    {
                        Some(decoded) => result.push(decoded),
                        None => {
                            result.push('\\');
                            result.push('u');
                            result.push('{');
                            result.push_str(&digits);
                            result.push('}');
                        }
                    }
                } else {
                    result.push('\\');
                    result.push('u');
                }
            }
            Some(other) => {
                result.push('\\');
                result.push(other);
            }
            None => result.push('\\'),
        }
    }
    result
}

fn unescape_json_string(value: &str) -> String {
    unescape_rust_literal(value)
}
