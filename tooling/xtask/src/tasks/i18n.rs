use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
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
    /// Prints the humanized action keys generated from action declarations.
    Actions(ExtractArgs),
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
        I18nCommand::Actions(args) => run_actions(args),
        I18nCommand::Check(args) => run_check(args),
    }
}

#[derive(Default, Deserialize)]
struct Allowlist {
    #[serde(default)]
    untranslated: Vec<String>,
    /// Exact source strings that are user-visible but intentionally not
    /// translated (for example product names or values that must stay as-is).
    #[serde(default)]
    hardcoded: Vec<String>,
    /// Files whose hardcoded-string findings are intentionally ignored.
    #[serde(default)]
    hardcoded_files: Vec<String>,
    /// Controlled data sources that feed user-visible strings into a
    /// namespace at runtime, such as settings page data or enum variants.
    #[serde(default)]
    dynamic_sources: Vec<DynamicSource>,
    /// Variable-key runtime lookups that must be justified by a source.
    #[serde(default)]
    dynamic_lookups: Vec<DynamicLookup>,
    /// Files registering settings dropdown renderers with `add_basic_renderer`.
    #[serde(default)]
    enum_registration_files: Vec<String>,
    /// Files or directories defining the enums rendered by settings dropdowns.
    #[serde(default)]
    enum_definition_files: Vec<String>,
    /// Source paths scanned for action declarations when an action_registry
    /// dynamic source is configured.
    #[serde(default)]
    action_source_paths: Vec<String>,
}

#[derive(Default, Deserialize)]
struct DynamicSource {
    id: String,
    namespace: String,
    extractor: String,
    #[serde(default)]
    file: Option<String>,
    #[serde(default)]
    optional: bool,
    reason: String,
}

#[derive(Default, Deserialize)]
struct DynamicLookup {
    file: String,
    function: String,
    namespace: String,
    #[serde(default)]
    keys_from: Vec<String>,
    #[serde(default)]
    fallback: bool,
    reason: String,
}

#[derive(Default)]
struct ExtractedKeys {
    keys: BTreeMap<String, Vec<String>>,
    dynamic_calls: Vec<(String, DynamicCall)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DynamicCall {
    function: String,
    namespace: Option<String>,
    call: String,
}

#[derive(Default)]
struct DynamicKeys {
    required: BTreeMap<String, Vec<String>>,
    optional: BTreeMap<String, Vec<String>>,
}

fn run_extract(args: ExtractArgs) -> Result<()> {
    let paths = selected_paths(&args.only);
    let keys = extract_keys(&paths)?.keys;

    for (key, files) in keys {
        println!("{key}\t{}", files.join(", "));
    }

    Ok(())
}

fn run_actions(args: ExtractArgs) -> Result<()> {
    let paths = selected_paths(&args.only);
    let actions = extract_action_keys(&paths)?;

    for (key, files) in actions {
        println!("{key}\t{}", files.join(", "));
    }

    Ok(())
}

fn run_check(args: CheckArgs) -> Result<()> {
    let paths = selected_paths(&args.only);
    let extracted = extract_keys(&paths)?;
    let keys = extracted.keys;
    let allowlist = load_allowlist()?;
    let dynamic_keys = extract_dynamic_keys(&allowlist)?;
    let resource = load_resource()?;
    let duplicates = find_duplicate_keys()?;
    let allowed_untranslated: HashSet<&str> =
        allowlist.untranslated.iter().map(String::as_str).collect();
    let mut allowlist_errors = validate_allowlist(&allowlist);
    allowlist_errors.extend(validate_dynamic_calls(
        &allowlist,
        &extracted.dynamic_calls,
        args.only.is_empty(),
    ));

    let mut missing = find_missing_keys(&keys, &dynamic_keys, &resource);
    let mut untranslated = Vec::new();
    let mut placeholder_mismatches = Vec::new();

    for (key, value) in &resource {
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
        find_unused_keys(&resource, &keys, &dynamic_keys)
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
    report("allowlist and dynamic lookup errors", &allowlist_errors);

    if missing.is_empty()
        && untranslated.is_empty()
        && placeholder_mismatches.is_empty()
        && duplicates.is_empty()
        && unused.is_empty()
        && hardcoded.is_empty()
        && allowlist_errors.is_empty()
    {
        println!(
            "i18n check passed: {} keys scanned, {} resource entries validated ({} missing, {} untranslated, {} placeholder mismatches, {} duplicate, {} unused, {} hardcoded, {} allowlist errors)",
            keys.len() + dynamic_keys.required.len(),
            resource.len(),
            missing.len(),
            untranslated.len(),
            placeholder_mismatches.len(),
            duplicates.len(),
            unused.len(),
            hardcoded.len(),
            allowlist_errors.len()
        );
        Ok(())
    } else {
        bail!(
            "i18n check failed: {} missing, {} untranslated, {} placeholder mismatches, {} duplicate, {} unused, {} hardcoded, {} allowlist errors",
            missing.len(),
            untranslated.len(),
            placeholder_mismatches.len(),
            duplicates.len(),
            unused.len(),
            hardcoded.len(),
            allowlist_errors.len()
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

fn find_missing_keys(
    keys: &BTreeMap<String, Vec<String>>,
    dynamic_keys: &DynamicKeys,
    resource: &HashMap<String, String>,
) -> Vec<String> {
    let mut missing = Vec::new();
    for (key, files) in keys.iter().chain(dynamic_keys.required.iter()) {
        if !resource.contains_key(key) {
            missing.push(format!("{key} ({})", files.join(", ")));
        }
    }
    missing
}

fn selected_paths(only: &[String]) -> Vec<PathBuf> {
    if only.is_empty() {
        vec![PathBuf::from("crates")]
    } else {
        only.iter().map(PathBuf::from).collect()
    }
}

fn extract_keys(paths: &[PathBuf]) -> Result<ExtractedKeys> {
    let mut keys: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut dynamic_calls = Vec::new();

    for path in paths {
        for file in rust_files(path)? {
            let source = fs::read_to_string(&file)
                .with_context(|| format!("failed to read {}", file.display()))?;
            let display = file.display().to_string().replace('\\', "/");

            let mut extracted = extract_source(&source)
                .with_context(|| format!("failed to scan Rust source {}", file.display()))?;
            let mut matched = std::mem::take(&mut extracted.keys);
            matched.sort();
            matched.dedup();
            for key in matched {
                keys.entry(key).or_default().push(display.clone());
            }
            // The i18n crate's own wrappers and macros are the lookup
            // implementation, not UI call sites that consume dynamic keys.
            if !display.starts_with("crates/i18n/src/") {
                for call in extracted.dynamic_calls {
                    dynamic_calls.push((display.clone(), call));
                }
            }
        }
    }

    Ok(ExtractedKeys {
        keys,
        dynamic_calls,
    })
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

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Ident(String),
    StringLiteral(String),
    OtherLiteral,
    Punct(char),
}

fn is_ident_start(character: char) -> bool {
    character == '_' || character.is_alphabetic()
}

fn is_ident_continue(character: char) -> bool {
    character == '_' || character.is_alphanumeric()
}

fn normalize_line_endings(value: &str) -> String {
    value.chars().filter(|character| *character != '\r').collect()
}

/// Lexes the subset of Rust needed to find translation call sites reliably:
/// comments are skipped, string literals are decoded (including raw strings and
/// backslash-newline continuations), and character literals are separated from
/// lifetimes so neither is confused with punctuation or identifiers.
fn tokenize_rust(source: &str) -> Result<Vec<Token>> {
    let characters: Vec<char> = source.chars().collect();
    let mut tokens = Vec::new();
    let mut index = 0;
    while index < characters.len() {
        let character = characters[index];
        if character.is_whitespace() {
            index += 1;
            continue;
        }
        if character == '/' && characters.get(index + 1) == Some(&'/') {
            index += 2;
            while index < characters.len() && characters[index] != '\n' {
                index += 1;
            }
            continue;
        }
        if character == '/' && characters.get(index + 1) == Some(&'*') {
            let mut depth = 1usize;
            index += 2;
            while index < characters.len() && depth > 0 {
                if characters[index] == '/' && characters.get(index + 1) == Some(&'*') {
                    depth += 1;
                    index += 2;
                } else if characters[index] == '*' && characters.get(index + 1) == Some(&'/') {
                    depth -= 1;
                    index += 2;
                } else {
                    index += 1;
                }
            }
            if depth != 0 {
                bail!("unterminated block comment while scanning Rust source");
            }
            continue;
        }

        let raw_prefix_len = if character == 'r' {
            Some(1)
        } else if (character == 'b' || character == 'c')
            && characters.get(index + 1) == Some(&'r')
        {
            Some(2)
        } else {
            None
        };
        if let Some(prefix_len) = raw_prefix_len {
            let hashes_start = index + prefix_len;
            let mut cursor = hashes_start;
            while cursor < characters.len() && characters[cursor] == '#' {
                cursor += 1;
            }
            if cursor < characters.len() && characters[cursor] == '"' {
                let hash_count = cursor - hashes_start;
                cursor += 1;
                let mut content = String::new();
                let mut closed = false;
                while cursor < characters.len() {
                    if characters[cursor] == '"' {
                        let mut matched_hashes = 0;
                        while matched_hashes < hash_count
                            && characters.get(cursor + 1 + matched_hashes) == Some(&'#')
                        {
                            matched_hashes += 1;
                        }
                        if matched_hashes == hash_count {
                            cursor += 1 + hash_count;
                            closed = true;
                            break;
                        }
                    }
                    content.push(characters[cursor]);
                    cursor += 1;
                }
                if !closed {
                    bail!("unterminated raw string literal while scanning Rust source");
                }
                if prefix_len == 1 {
                    tokens.push(Token::StringLiteral(normalize_line_endings(&content)));
                } else {
                    tokens.push(Token::OtherLiteral);
                }
                index = cursor;
                continue;
            }
            if prefix_len == 1
                && characters.get(index + 1) == Some(&'#')
                && characters
                    .get(index + 2)
                    .is_some_and(|next| is_ident_start(*next))
            {
                let mut cursor = index + 2;
                let mut ident = String::new();
                while cursor < characters.len() && is_ident_continue(characters[cursor]) {
                    ident.push(characters[cursor]);
                    cursor += 1;
                }
                tokens.push(Token::Ident(ident));
                index = cursor;
                continue;
            }
        }

        let string_prefix_len = if character == '"' {
            Some(1)
        } else if (character == 'b' || character == 'c')
            && characters.get(index + 1) == Some(&'"')
        {
            Some(2)
        } else {
            None
        };
        if let Some(prefix_len) = string_prefix_len {
            let mut cursor = index + prefix_len;
            let mut content = String::new();
            let mut closed = false;
            while cursor < characters.len() {
                let current = characters[cursor];
                if current == '\\' {
                    content.push(current);
                    cursor += 1;
                    if cursor < characters.len() {
                        let escaped = characters[cursor];
                        content.push(escaped);
                        if escaped == '\r' && characters.get(cursor + 1) == Some(&'\n') {
                            content.push('\n');
                            cursor += 2;
                        } else {
                            cursor += 1;
                        }
                    }
                    continue;
                }
                if current == '"' {
                    cursor += 1;
                    closed = true;
                    break;
                }
                content.push(current);
                cursor += 1;
            }
            if !closed {
                bail!("unterminated string literal while scanning Rust source");
            }
            if prefix_len == 1 {
                tokens.push(Token::StringLiteral(unescape_rust_literal(&content)));
            } else {
                tokens.push(Token::OtherLiteral);
            }
            index = cursor;
            continue;
        }

        let char_literal_prefix = if character == '\'' {
            Some(1)
        } else if character == 'b' && characters.get(index + 1) == Some(&'\'') {
            Some(2)
        } else {
            None
        };
        if let Some(prefix_len) = char_literal_prefix {
            let mut cursor = index + prefix_len;
            let is_char_literal = if characters.get(cursor) == Some(&'\\') {
                true
            } else {
                characters.get(cursor + 1) == Some(&'\'')
            };
            if is_char_literal {
                if characters.get(cursor) == Some(&'\\') {
                    cursor += 2;
                    while cursor < characters.len() && characters[cursor] != '\'' {
                        cursor += 1;
                    }
                } else {
                    cursor += 1;
                }
                if characters.get(cursor) != Some(&'\'') {
                    bail!("unterminated character literal while scanning Rust source");
                }
                tokens.push(Token::OtherLiteral);
                index = cursor + 1;
                continue;
            }
            if prefix_len == 1 {
                let mut cursor = index + 1;
                while cursor < characters.len() && is_ident_continue(characters[cursor]) {
                    cursor += 1;
                }
                index = cursor;
                continue;
            }
        }

        if is_ident_start(character) {
            let mut cursor = index;
            let mut ident = String::new();
            while cursor < characters.len() && is_ident_continue(characters[cursor]) {
                ident.push(characters[cursor]);
                cursor += 1;
            }
            tokens.push(Token::Ident(ident));
            index = cursor;
            continue;
        }

        if character.is_ascii_digit() {
            let mut cursor = index + 1;
            while cursor < characters.len()
                && (characters[cursor].is_ascii_alphanumeric()
                    || characters[cursor] == '_'
                    || characters[cursor] == '.')
            {
                cursor += 1;
            }
            tokens.push(Token::OtherLiteral);
            index = cursor;
            continue;
        }

        tokens.push(Token::Punct(character));
        index += 1;
    }
    Ok(tokens)
}

fn is_punct(token: &Token, expected: char) -> bool {
    matches!(token, Token::Punct(character) if *character == expected)
}

fn is_open_delimiter(token: &Token) -> bool {
    matches!(token, Token::Punct('(' | '[' | '{'))
}

fn matching_delimiter(tokens: &[Token], open_index: usize) -> Option<usize> {
    let mut expected = Vec::new();
    for (offset, token) in tokens[open_index..].iter().enumerate() {
        if let Token::Punct(character) = token {
            match character {
                '(' => expected.push(')'),
                '[' => expected.push(']'),
                '{' => expected.push('}'),
                ')' | ']' | '}' => {
                    if expected.pop() != Some(*character) {
                        return None;
                    }
                    if expected.is_empty() {
                        return Some(open_index + offset);
                    }
                }
                _ => {}
            }
        }
    }
    None
}

fn matching_open_delimiter(tokens: &[Token], close_index: usize) -> Option<usize> {
    let mut expected = Vec::new();
    for index in (0..=close_index).rev() {
        if let Token::Punct(character) = &tokens[index] {
            match character {
                ')' => expected.push('('),
                ']' => expected.push('['),
                '}' => expected.push('{'),
                '(' | '[' | '{' => {
                    if expected.pop() != Some(*character) {
                        return None;
                    }
                    if expected.is_empty() {
                        return Some(index);
                    }
                }
                _ => {}
            }
        }
    }
    None
}

fn contains_ident(tokens: &[Token], expected: &str) -> bool {
    tokens
        .iter()
        .any(|token| matches!(token, Token::Ident(name) if name == expected))
}

fn split_top_level(tokens: &[Token], separator: char) -> Vec<&[Token]> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut depth = 0usize;
    for (index, token) in tokens.iter().enumerate() {
        if let Token::Punct(character) = token {
            match character {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth = depth.saturating_sub(1),
                _ if *character == separator && depth == 0 => {
                    parts.push(&tokens[start..index]);
                    start = index + 1;
                }
                _ => {}
            }
        }
    }
    parts.push(&tokens[start..]);
    parts
}

struct ExtractedSource {
    keys: Vec<String>,
    dynamic_calls: Vec<DynamicCall>,
}

#[cfg(test)]
fn extract_keys_from_source(source: &str) -> Result<Vec<String>> {
    Ok(extract_source(source)?.keys)
}

fn extract_source(source: &str) -> Result<ExtractedSource> {
    let tokens = tokenize_rust(source)?;
    let mut keys = Vec::new();
    let mut dynamic_calls = Vec::new();
    let test_ranges = cfg_test_ranges(&tokens);
    let constants = string_constants(&tokens);
    let functions = function_ranges(&tokens);

    for index in 0..tokens.len() {
        let Token::Ident(name) = &tokens[index] else {
            continue;
        };
        if tokens.get(index + 1).is_some_and(|token| is_punct(token, '!'))
            && tokens.get(index + 2).is_some_and(is_open_delimiter)
        {
            if matches!(name.as_str(), "tr" | "trc") {
                if let Some(close) = matching_delimiter(&tokens, index + 2) {
                    macro_keys(name, &tokens[index + 3..close], &mut keys);
                }
            }
        }

        if !tokens.get(index + 1).is_some_and(|token| is_punct(token, '(')) {
            continue;
        }
        if matches!(tokens.get(index.wrapping_sub(1)), Some(Token::Ident(previous)) if previous == "fn")
        {
            continue;
        }
        if test_ranges
            .iter()
            .any(|(start, end)| *start <= index && index <= *end)
        {
            continue;
        }
        let Some(close) = matching_delimiter(&tokens, index + 1) else {
            continue;
        };
        let function = enclosing_function_name(&functions, index);
        if let Some((literal_keys, dynamic_call)) = runtime_function_call(
            name,
            &tokens[index + 2..close],
            &constants,
            &function,
        ) {
            keys.extend(literal_keys);
            if let Some(dynamic_call) = dynamic_call {
                dynamic_calls.push(dynamic_call);
            }
        }
    }

    Ok(ExtractedSource {
        keys,
        dynamic_calls,
    })
}

fn macro_keys(name: &str, arguments: &[Token], keys: &mut Vec<String>) {
    match name {
        "tr" => {
            if let Some(Token::StringLiteral(source)) = arguments.first() {
                keys.push(source.clone());
                return;
            }
            if arguments.len() >= 5
                && matches!(arguments.first(), Some(Token::Ident(context)) if context == "ctxt")
                && is_punct(&arguments[1], '=')
                && is_punct(&arguments[3], ',')
            {
                if let (Token::StringLiteral(context), Token::StringLiteral(source)) =
                    (&arguments[2], &arguments[4])
                {
                    keys.push(format!("{context}{KEY_SEPARATOR}{source}"));
                }
            }
        }
        "trc" => {
            if arguments.len() >= 3 && is_punct(&arguments[1], ',') {
                if let (Token::StringLiteral(context), Token::StringLiteral(source)) =
                    (&arguments[0], &arguments[2])
                {
                    keys.push(format!("{context}{KEY_SEPARATOR}{source}"));
                }
            }
        }
        _ => {}
    }
}

fn runtime_function_call(
    name: &str,
    arguments: &[Token],
    constants: &HashMap<String, String>,
    function: &str,
) -> Option<(Vec<String>, Option<DynamicCall>)> {
    let is_common = matches!(name, "translate_runtime" | "translate_dynamic" | "tr_dyn");
    let is_action = matches!(name, "translate_action" | "translate_action_label");
    let is_namespaced = matches!(
        name,
        "translate_in" | "translate_runtime_in" | "translate_dynamic_in" | "tr_dyn_in"
    );
    if !is_common && !is_action && !is_namespaced {
        return None;
    }

    let parts = split_top_level(arguments, ',');
    let (namespace, source_token) = if is_common {
        (
            Some("$common".to_owned()),
            parts.first().and_then(|part| part.first()),
        )
    } else if is_action {
        (
            Some("action".to_owned()),
            parts.first().and_then(|part| part.first()),
        )
    } else {
        let namespace = match parts.first().and_then(|part| part.first()) {
            Some(Token::StringLiteral(namespace)) => Some(namespace.clone()),
            Some(Token::Ident(identifier)) => constants.get(identifier).cloned(),
            _ => None,
        };
        (namespace, parts.get(1).and_then(|part| part.first()))
    };

    if let (Some(namespace), Some(Token::StringLiteral(source))) = (namespace.as_ref(), source_token)
    {
        let key = if is_common {
            source.clone()
        } else {
            format!("{namespace}{KEY_SEPARATOR}{source}")
        };
        return Some((vec![key], None));
    }

    let call = format!("{name}({})", describe_tokens(arguments));
    Some((
        Vec::new(),
        Some(DynamicCall {
            function: function.to_owned(),
            namespace,
            call,
        }),
    ))
}

fn describe_tokens(tokens: &[Token]) -> String {
    tokens
        .iter()
        .map(|token| match token {
            Token::Ident(value) | Token::StringLiteral(value) => value.clone(),
            Token::OtherLiteral => "<literal>".to_owned(),
            Token::Punct(character) => character.to_string(),
        })
        .collect()
}

fn string_constants(tokens: &[Token]) -> HashMap<String, String> {
    let mut constants = HashMap::new();
    for index in 0..tokens.len() {
        if !matches!(&tokens[index], Token::Ident(keyword) if keyword == "const") {
            continue;
        }
        let Some(Token::Ident(name)) = tokens.get(index + 1) else {
            continue;
        };
        let mut cursor = index + 2;
        while cursor < tokens.len() && !is_punct(&tokens[cursor], ';') {
            if is_punct(&tokens[cursor], '=') {
                if let Some(Token::StringLiteral(value)) = tokens.get(cursor + 1) {
                    constants.insert(name.clone(), value.clone());
                }
                break;
            }
            cursor += 1;
        }
    }
    constants
}

fn function_ranges(tokens: &[Token]) -> Vec<(usize, usize, String)> {
    let mut ranges = Vec::new();
    for index in 0..tokens.len() {
        if !matches!(&tokens[index], Token::Ident(keyword) if keyword == "fn") {
            continue;
        }
        let Some(Token::Ident(name)) = tokens.get(index + 1) else {
            continue;
        };
        let mut cursor = index + 2;
        while cursor < tokens.len()
            && !is_punct(&tokens[cursor], '{')
            && !is_punct(&tokens[cursor], ';')
        {
            cursor += 1;
        }
        if cursor < tokens.len() && is_punct(&tokens[cursor], '{') {
            if let Some(end) = matching_delimiter(tokens, cursor) {
                ranges.push((cursor, end, name.clone()));
            }
        }
    }
    ranges
}

fn enclosing_function_name(ranges: &[(usize, usize, String)], token_index: usize) -> String {
    ranges
        .iter()
        .filter(|(start, end, _)| *start <= token_index && token_index <= *end)
        .max_by_key(|(start, _, _)| *start)
        .map(|(_, _, name)| name.clone())
        .unwrap_or_else(|| "<module>".to_owned())
}

fn cfg_test_ranges(tokens: &[Token]) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    for index in 0..tokens.len() {
        if !is_punct(&tokens[index], '#')
            || !tokens
                .get(index + 1)
                .is_some_and(|token| is_punct(token, '['))
        {
            continue;
        }
        let Some(close) = matching_delimiter(tokens, index + 1) else {
            continue;
        };
        let attribute = &tokens[index + 2..close];
        if !matches!(attribute.first(), Some(Token::Ident(name)) if name == "cfg")
            || !contains_ident(attribute, "test")
        {
            continue;
        }
        let mut cursor = close + 1;
        while cursor < tokens.len() {
            if is_punct(&tokens[cursor], ';') {
                ranges.push((index, cursor));
                break;
            }
            if is_punct(&tokens[cursor], '{') {
                if let Some(end) = matching_delimiter(tokens, cursor) {
                    ranges.push((index, end));
                }
                break;
            }
            cursor += 1;
        }
    }
    ranges
}

fn preceding_attributes(tokens: &[Token], item_index: usize) -> Vec<&[Token]> {
    let mut position = item_index;
    if position > 0
        && matches!(&tokens[position - 1], Token::Ident(visibility) if visibility == "pub")
    {
        position -= 1;
    } else if position > 0 && is_punct(&tokens[position - 1], ')') {
        if let Some(open) = matching_open_delimiter(tokens, position - 1) {
            if open > 0
                && matches!(&tokens[open - 1], Token::Ident(visibility) if visibility == "pub")
            {
                position = open - 1;
            }
        }
    }

    let mut attributes = Vec::new();
    while position > 1 && is_punct(&tokens[position - 1], ']') {
        let Some(open) = matching_open_delimiter(tokens, position - 1) else {
            break;
        };
        if open == 0 || !is_punct(&tokens[open - 1], '#') {
            break;
        }
        attributes.push(&tokens[open + 1..position - 1]);
        position = open - 1;
    }
    attributes.reverse();
    attributes
}

fn strum_name_overrides(tokens: &[Token]) -> Result<(Vec<String>, Option<String>)> {
    let mut serialize = Vec::new();
    let mut to_string = None;
    let mut index = 0;
    while index < tokens.len() {
        if let Token::Ident(name) = &tokens[index] {
            if matches!(name.as_str(), "serialize_all" | "prefix" | "suffix" | "crate")
                && tokens
                    .get(index.wrapping_add(1))
                    .is_some_and(|token| is_punct(token, '='))
            {
                bail!("unsupported strum attribute `{name}` in settings enum scan");
            }
            if matches!(name.as_str(), "serialize" | "to_string")
                && tokens
                    .get(index.wrapping_add(1))
                    .is_some_and(|token| is_punct(token, '='))
            {
                if let Some(Token::StringLiteral(value)) = tokens.get(index.wrapping_add(2)) {
                    if name == "to_string" {
                        to_string = Some(value.clone());
                    } else {
                        serialize.push(value.clone());
                    }
                    index += 3;
                    continue;
                }
            }
        }
        index += 1;
    }
    Ok((serialize, to_string))
}

fn parse_enum_variant(segment: &[Token]) -> Result<Option<(String, String)>> {
    let mut position = 0;
    let mut attributes = Vec::new();
    while position + 1 < segment.len()
        && is_punct(&segment[position], '#')
        && is_punct(&segment[position + 1], '[')
    {
        let Some(close) = matching_delimiter(segment, position + 1) else {
            bail!("unterminated variant attribute in settings enum scan");
        };
        attributes.push(&segment[position + 2..close]);
        position = close + 1;
    }
    let Some(Token::Ident(variant_name)) = segment.get(position) else {
        return Ok(None);
    };

    let mut serialize = Vec::new();
    let mut to_string = None;
    let mut discriminant_serialize = Vec::new();
    let mut discriminant_to_string = None;
    for attribute in attributes {
        let Some(Token::Ident(attribute_name)) = attribute.first() else {
            continue;
        };
        if attribute_name == "strum"
            && attribute
                .get(1)
                .is_some_and(|token| is_punct(token, '('))
        {
            let Some(close) = matching_delimiter(attribute, 1) else {
                continue;
            };
            let (values, string) = strum_name_overrides(&attribute[2..close])?;
            serialize.extend(values);
            if string.is_some() {
                to_string = string;
            }
        } else if attribute_name == "strum_discriminants"
            && attribute
                .get(1)
                .is_some_and(|token| is_punct(token, '('))
        {
            let Some(close) = matching_delimiter(attribute, 1) else {
                continue;
            };
            let inner = &attribute[2..close];
            for index in 0..inner.len() {
                if matches!(&inner[index], Token::Ident(name) if name == "strum")
                    && inner
                        .get(index + 1)
                        .is_some_and(|token| is_punct(token, '('))
                {
                    if let Some(inner_close) = matching_delimiter(inner, index + 1) {
                        let (values, string) =
                            strum_name_overrides(&inner[index + 2..inner_close])?;
                        discriminant_serialize.extend(values);
                        if string.is_some() {
                            discriminant_to_string = string;
                        }
                    }
                }
            }
        }
    }

    let label = to_string
        .or_else(|| {
            serialize
                .into_iter()
                .max_by_key(String::len)
        })
        .unwrap_or_else(|| variant_name.clone());
    let discriminant_label = discriminant_to_string.unwrap_or_else(|| {
        discriminant_serialize
            .into_iter()
            .max_by_key(String::len)
            .unwrap_or_else(|| variant_name.clone())
    });
    Ok(Some((label, discriminant_label)))
}

fn enum_labels_from_tokens(tokens: &[Token]) -> Result<Vec<(String, Vec<String>)>> {
    let mut enums = Vec::new();
    for index in 0..tokens.len() {
        if !matches!(&tokens[index], Token::Ident(name) if name == "enum") {
            continue;
        }
        let Some(Token::Ident(enum_name)) = tokens.get(index + 1) else {
            continue;
        };
        let mut brace = index + 2;
        while brace < tokens.len()
            && !is_punct(&tokens[brace], '{')
            && !is_punct(&tokens[brace], ';')
        {
            brace += 1;
        }
        if brace >= tokens.len() || !is_punct(&tokens[brace], '{') {
            continue;
        }
        let Some(end) = matching_delimiter(tokens, brace) else {
            bail!("unterminated enum `{enum_name}` in settings enum scan");
        };

        let mut derive_variant_names = false;
        let mut has_discriminants = false;
        let mut discriminants_variant_names = false;
        for attribute in preceding_attributes(tokens, index) {
            let Some(Token::Ident(attribute_name)) = attribute.first() else {
                continue;
            };
            match attribute_name.as_str() {
                "derive"
                    if attribute
                        .get(1)
                        .is_some_and(|token| is_punct(token, '(')) =>
                {
                    if contains_ident(attribute, "VariantNames") {
                        derive_variant_names = true;
                    }
                    if contains_ident(attribute, "EnumDiscriminants") {
                        has_discriminants = true;
                    }
                }
                "strum_discriminants"
                    if attribute
                        .get(1)
                        .is_some_and(|token| is_punct(token, '(')) =>
                {
                    if contains_ident(attribute, "VariantNames") {
                        discriminants_variant_names = true;
                    }
                }
                "strum"
                    if attribute
                        .get(1)
                        .is_some_and(|token| is_punct(token, '(')) =>
                {
                    if let Some(close) = matching_delimiter(attribute, 1) {
                        strum_name_overrides(&attribute[2..close])?;
                    }
                }
                _ => {}
            }
        }
        if !derive_variant_names && !(has_discriminants && discriminants_variant_names) {
            continue;
        }

        let mut labels = Vec::new();
        let mut discriminant_labels = Vec::new();
        for variant in split_top_level(&tokens[brace + 1..end], ',') {
            if let Some((label, discriminant_label)) = parse_enum_variant(variant)? {
                labels.push(label);
                discriminant_labels.push(discriminant_label);
            }
        }
        if derive_variant_names {
            enums.push((enum_name.clone(), labels));
        }
        if has_discriminants && discriminants_variant_names {
            enums.push((format!("{enum_name}Discriminants"), discriminant_labels));
        }
    }
    Ok(enums)
}

fn manual_variant_names_from_tokens(tokens: &[Token]) -> Result<Vec<(String, Vec<String>)>> {
    let mut implementations = Vec::new();
    for index in 0..tokens.len() {
        if !matches!(&tokens[index], Token::Ident(name) if name == "impl") {
            continue;
        }
        let mut cursor = index + 1;
        let mut mentions_variant_names = false;
        while cursor < tokens.len()
            && !is_punct(&tokens[cursor], '{')
            && !is_punct(&tokens[cursor], ';')
        {
            if matches!(&tokens[cursor], Token::Ident(name) if name == "VariantNames") {
                mentions_variant_names = true;
            }
            cursor += 1;
        }
        if !mentions_variant_names || cursor >= tokens.len() || !is_punct(&tokens[cursor], '{') {
            continue;
        }
        let Some(Token::Ident(type_name)) = tokens.get(cursor.wrapping_sub(1)) else {
            continue;
        };
        let Some(end) = matching_delimiter(tokens, cursor) else {
            continue;
        };
        let body = &tokens[cursor + 1..end];
        let Some(constants_index) = body.iter().position(
            |token| matches!(token, Token::Ident(name) if name == "VARIANTS"),
        ) else {
            continue;
        };
        let mut label_cursor = constants_index + 1;
        while label_cursor < body.len() && !is_punct(&body[label_cursor], '=') {
            label_cursor += 1;
        }
        let mut labels = Vec::new();
        while label_cursor < body.len() && !is_punct(&body[label_cursor], ';') {
            if let Token::StringLiteral(label) = &body[label_cursor] {
                labels.push(label.clone());
            }
            label_cursor += 1;
        }
        if !labels.is_empty() {
            implementations.push((type_name.clone(), labels));
        }
    }
    Ok(implementations)
}

fn registered_dropdown_types(tokens: &[Token]) -> Vec<String> {
    let mut types = Vec::new();
    for index in 0..tokens.len() {
        if !matches!(&tokens[index], Token::Ident(name) if name == "add_basic_renderer")
            || !tokens.get(index + 1).is_some_and(|token| is_punct(token, ':'))
            || !tokens.get(index + 2).is_some_and(|token| is_punct(token, ':'))
            || !tokens.get(index + 3).is_some_and(|token| is_punct(token, '<'))
        {
            continue;
        }
        let open = index + 3;
        let mut depth = 1usize;
        let mut close = open + 1;
        while close < tokens.len() && depth > 0 {
            if is_punct(&tokens[close], '<') {
                depth += 1;
            } else if is_punct(&tokens[close], '>') {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            close += 1;
        }
        if depth != 0
            || !tokens.get(close + 1).is_some_and(|token| is_punct(token, '('))
            || !matches!(tokens.get(close + 2), Some(Token::Ident(name)) if name == "render_dropdown")
        {
            continue;
        }
        if let Some(type_name) = tokens[open + 1..close].iter().rev().find_map(|token| {
            if let Token::Ident(name) = token {
                Some(name.clone())
            } else {
                None
            }
        }) {
            types.push(type_name);
        }
    }
    types.sort();
    types.dedup();
    types
}

#[derive(Default)]
struct ActionAttributes {
    namespace: Option<String>,
    name: Option<String>,
    no_register: bool,
    derives_action: bool,
}

fn parse_action_attributes(attributes: &[&[Token]]) -> ActionAttributes {
    let mut parsed = ActionAttributes::default();
    for attribute in attributes {
        let Some(Token::Ident(attribute_name)) = attribute.first() else {
            continue;
        };
        if attribute_name == "derive"
            && attribute
                .get(1)
                .is_some_and(|token| is_punct(token, '('))
        {
            if contains_ident(attribute, "Action") {
                parsed.derives_action = true;
            }
        } else if attribute_name == "action"
            && attribute
                .get(1)
                .is_some_and(|token| is_punct(token, '('))
        {
            let Some(close) = matching_delimiter(attribute, 1) else {
                continue;
            };
            let inner = &attribute[2..close];
            for meta in split_top_level(inner, ',') {
                let Some(Token::Ident(key)) = meta.first() else {
                    continue;
                };
                match key.as_str() {
                    "namespace" => {
                        if meta.get(1).is_some_and(|token| is_punct(token, '=')) {
                            if let Some(Token::Ident(namespace)) = meta.get(2) {
                                parsed.namespace = Some(namespace.clone());
                            }
                        }
                    }
                    "name" => {
                        if meta.get(1).is_some_and(|token| is_punct(token, '=')) {
                            if let Some(Token::StringLiteral(name)) = meta.get(2) {
                                parsed.name = Some(name.clone());
                            }
                        }
                    }
                    "no_register" => parsed.no_register = true,
                    _ => {}
                }
            }
        }
    }
    parsed
}

fn leading_attributes(segment: &[Token]) -> (Vec<&[Token]>, usize) {
    let mut attributes = Vec::new();
    let mut position = 0;
    while position + 1 < segment.len()
        && is_punct(&segment[position], '#')
        && is_punct(&segment[position + 1], '[')
    {
        let Some(close) = matching_delimiter(segment, position + 1) else {
            break;
        };
        attributes.push(&segment[position + 2..close]);
        position = close + 1;
    }
    (attributes, position)
}

fn full_action_name(namespace: Option<String>, name: String) -> String {
    match namespace {
        Some(namespace) if !namespace.is_empty() => format!("{namespace}::{name}"),
        _ => name,
    }
}

fn parse_actions_macro(contents: &[Token], names: &mut BTreeSet<String>) -> Result<()> {
    let parts = split_top_level(contents, ',');
    let first = parts.first().copied().unwrap_or(&[]);
    let (namespace, list) = if first
        .first()
        .is_some_and(|token| is_punct(token, '['))
    {
        (None, contents)
    } else {
        let namespace = first
            .iter()
            .filter_map(|token| match token {
                Token::Ident(part) => Some(part.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("::");
        let namespace = (!namespace.is_empty()).then_some(namespace);
        (namespace, parts.get(1).copied().unwrap_or(&[]))
    };
    if !list.first().is_some_and(|token| is_punct(token, '[')) {
        return Ok(());
    }
    let Some(close) = matching_delimiter(list, 0) else {
        bail!("unterminated actions! action list");
    };
    for segment in split_top_level(&list[1..close], ',') {
        if segment.is_empty() {
            continue;
        }
        let (attributes, position) = leading_attributes(segment);
        let Some(Token::Ident(item_name)) = segment.get(position) else {
            continue;
        };
        let parsed = parse_action_attributes(&attributes);
        if parsed.no_register {
            continue;
        }
        let name = parsed.name.unwrap_or_else(|| item_name.clone());
        let namespace = parsed.namespace.or_else(|| namespace.clone());
        names.insert(full_action_name(namespace, name));
    }
    Ok(())
}

fn extract_actions_from_source(source: &str) -> Result<BTreeSet<String>> {
    let tokens = tokenize_rust(source)?;
    let mut names = BTreeSet::new();
    for index in 0..tokens.len() {
        let Token::Ident(name) = &tokens[index] else {
            continue;
        };
        if name == "actions"
            && tokens
                .get(index + 1)
                .is_some_and(|token| is_punct(token, '!'))
            && tokens.get(index + 2).is_some_and(is_open_delimiter)
        {
            if let Some(close) = matching_delimiter(&tokens, index + 2) {
                parse_actions_macro(&tokens[index + 3..close], &mut names)?;
            }
        }
        if matches!(name.as_str(), "struct" | "enum") {
            let Some(Token::Ident(item_name)) = tokens.get(index + 1) else {
                continue;
            };
            let attributes = preceding_attributes(&tokens, index);
            let parsed = parse_action_attributes(&attributes);
            if parsed.derives_action && !parsed.no_register {
                let action_name = parsed.name.unwrap_or_else(|| item_name.clone());
                names.insert(full_action_name(parsed.namespace, action_name));
            }
        }
    }
    Ok(names)
}

/// Mirrors `command_palette::humanize_action_name`; action resources are keyed
/// by this humanized form.
fn humanize_action_name(name: &str) -> String {
    let chars = name.chars().collect::<Vec<_>>();
    let capacity = name.len() + chars.iter().filter(|c| c.is_uppercase()).count();
    let mut result = String::with_capacity(capacity);
    let mut index = 0;

    while index < chars.len() {
        let char = chars[index];
        if char == ':' {
            if result.ends_with(':') {
                result.push(' ');
            } else {
                result.push(':');
            }
            index += 1;
        } else if char == '_' {
            result.push(' ');
            index += 1;
        } else if char.is_uppercase() {
            let start = index;
            index += 1;
            while chars
                .get(index)
                .is_some_and(|next_char| next_char.is_uppercase())
            {
                index += 1;
            }

            let uppercase_run = &chars[start..index];
            if uppercase_run.len() > 1 {
                let split_before_last = chars
                    .get(index)
                    .is_some_and(|next_char| next_char.is_lowercase());
                let acronym_end = if split_before_last {
                    uppercase_run.len() - 1
                } else {
                    uppercase_run.len()
                };

                if acronym_end > 0 {
                    if !result.ends_with(' ') {
                        result.push(' ');
                    }
                    result.extend(&uppercase_run[..acronym_end]);
                }

                if split_before_last {
                    if !result.ends_with(' ') {
                        result.push(' ');
                    }
                    result.extend(uppercase_run[acronym_end].to_lowercase());
                }
            } else {
                if !result.ends_with(' ') {
                    result.push(' ');
                }
                result.extend(char.to_lowercase());
            }
        } else {
            result.push(char);
            index += 1;
        }
    }

    result
}

fn extract_action_keys(paths: &[PathBuf]) -> Result<BTreeMap<String, Vec<String>>> {
    let mut actions: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for path in paths {
        for file in rust_files(path)? {
            let source = fs::read_to_string(&file)
                .with_context(|| format!("failed to read action source {}", file.display()))?;
            let display = file.display().to_string().replace('\\', "/");
            for action_name in extract_actions_from_source(&source)
                .with_context(|| format!("failed to scan actions in {}", file.display()))?
            {
                let key = humanize_action_name(&action_name);
                let entry = actions.entry(key).or_default();
                if !entry.contains(&display) {
                    entry.push(display.clone());
                }
            }
        }
    }
    Ok(actions)
}

fn extract_enum_sources(allowlist: &Allowlist) -> Result<BTreeMap<String, Vec<String>>> {
    let mut labels_by_enum: BTreeMap<String, (String, Vec<String>)> = BTreeMap::new();
    for path in &allowlist.enum_definition_files {
        for file in rust_files(Path::new(path))? {
            let source = fs::read_to_string(&file)
                .with_context(|| format!("failed to read enum source {}", file.display()))?;
            let tokens = tokenize_rust(&source)
                .with_context(|| format!("failed to scan enum source {}", file.display()))?;
            let display = file.display().to_string().replace('\\', "/");
            for (name, labels) in enum_labels_from_tokens(&tokens)
                .with_context(|| format!("failed to parse enums in {}", file.display()))?
            {
                labels_by_enum.insert(name, (display.clone(), labels));
            }
            for (name, labels) in manual_variant_names_from_tokens(&tokens)
                .with_context(|| format!("failed to parse VariantNames impls in {}", file.display()))?
            {
                labels_by_enum.insert(name, (display.clone(), labels));
            }
        }
    }

    for path in &allowlist.enum_registration_files {
        for file in rust_files(Path::new(path))? {
            let source = fs::read_to_string(&file)
                .with_context(|| format!("failed to read enum registration {}", file.display()))?;
            let tokens = tokenize_rust(&source)
                .with_context(|| format!("failed to scan enum registration {}", file.display()))?;
            let types = registered_dropdown_types(&tokens);
            if types.is_empty() {
                bail!(
                    "no render_dropdown registrations found in {}",
                    file.display()
                );
            }
            for type_name in types {
                if !labels_by_enum.contains_key(&type_name) {
                    bail!(
                        "no enum definition with VariantNames found for dropdown type `{type_name}`"
                    );
                }
            }
        }
    }

    let mut keys: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (_name, (definition_file, labels)) in &labels_by_enum {
        for label in labels {
            if label.trim().is_empty() {
                bail!("settings enum has an empty VariantNames label");
            }
            let entry = keys.entry(label.clone()).or_default();
            if !entry.contains(definition_file) {
                entry.push(definition_file.clone());
            }
        }
    }
    Ok(keys)
}

fn resource_key(namespace: &str, source: &str) -> String {
    if namespace == "$common" {
        source.to_owned()
    } else {
        format!("{namespace}{KEY_SEPARATOR}{source}")
    }
}

fn insert_paths(keys: &mut BTreeMap<String, Vec<String>>, key: String, paths: &[String]) {
    if key.trim().is_empty() {
        return;
    }
    let entry = keys.entry(key).or_default();
    for path in paths {
        if !entry.contains(path) {
            entry.push(path.clone());
        }
    }
}

/// Extracts UI copy stored as data in settings page definitions: `title`,
/// `description`, and `button_text` struct fields (plain strings or
/// `Some("...".into())`) and `SectionHeader("...")` items.
fn extract_page_data_keys(source: &str) -> Result<Vec<String>> {
    let tokens = tokenize_rust(source)?;
    let mut keys = Vec::new();
    for index in 0..tokens.len() {
        let Token::Ident(field) = &tokens[index] else {
            continue;
        };
        if matches!(field.as_str(), "title" | "description" | "button_text")
            && tokens
                .get(index + 1)
                .is_some_and(|token| is_punct(token, ':'))
        {
            if let Some(literal) = literal_field_value(&tokens[index + 2..]) {
                keys.push(literal);
            }
        } else if field == "SectionHeader"
            && tokens
                .get(index + 1)
                .is_some_and(|token| is_punct(token, '('))
        {
            if let Some(Token::StringLiteral(literal)) = tokens.get(index + 2) {
                if tokens
                    .get(index + 3)
                    .is_some_and(|token| is_punct(token, ')') || is_punct(token, ','))
                {
                    keys.push(literal.clone());
                }
            }
        }
    }
    keys.sort();
    keys.dedup();
    Ok(keys)
}

fn literal_field_value(tokens: &[Token]) -> Option<String> {
    let mut depth = 0usize;
    let mut end = tokens.len();
    for (index, token) in tokens.iter().enumerate() {
        if let Token::Punct(character) = token {
            match character {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => {
                    if depth == 0 {
                        end = index;
                        break;
                    }
                    depth -= 1;
                }
                ',' | ';' if depth == 0 => {
                    end = index;
                    break;
                }
                _ => {}
            }
        }
    }
    let expression = &tokens[..end];
    if expression.is_empty() {
        return None;
    }
    let mut inner = if matches!(expression.first(), Some(Token::Ident(name)) if name == "Some")
        && expression
            .get(1)
            .is_some_and(|token| is_punct(token, '('))
        && matching_delimiter(expression, 1) == Some(expression.len() - 1)
    {
        &expression[2..expression.len() - 1]
    } else {
        expression
    };
    while inner.last().is_some_and(|token| is_punct(token, ',')) {
        inner = &inner[..inner.len() - 1];
    }
    let Some(Token::StringLiteral(value)) = inner.first() else {
        return None;
    };
    let rest = &inner[1..];
    if rest.is_empty() {
        return Some(value.clone());
    }
    if rest.first().is_some_and(|token| is_punct(token, '.'))
        && rest.last().is_some_and(|token| is_punct(token, ')'))
    {
        let conversion = &rest[1..rest.len() - 1];
        if !conversion.is_empty()
            && conversion.iter().all(|token| {
                matches!(token, Token::Ident(name) if matches!(name.as_str(), "into" | "to_string" | "to_owned"))
                    || is_punct(token, '(')
                    || is_punct(token, ')')
            })
        {
            return Some(value.clone());
        }
    }
    None
}

/// Keys that reach a namespace through data structures or runtime lookup instead
/// of a literal argument at the call site. Every namespace is declared in the
/// allowlist together with its extractor, and fallback lookups (for example a
/// `$common` retry after a namespaced miss) reuse the same controlled sources
/// without requiring duplicate entries.
fn extract_dynamic_keys(allowlist: &Allowlist) -> Result<DynamicKeys> {
    let mut sources_by_id: BTreeMap<String, BTreeMap<String, Vec<String>>> = BTreeMap::new();
    let mut enum_sources: Option<BTreeMap<String, Vec<String>>> = None;
    let mut dynamic = DynamicKeys::default();

    for source in &allowlist.dynamic_sources {
        if source.id.trim().is_empty() {
            bail!("dynamic source has an empty id");
        }
        if sources_by_id.contains_key(&source.id) {
            bail!("duplicate dynamic source id `{}`", source.id);
        }
        let extracted = match source.extractor.as_str() {
            "settings_page_data" => {
                let path = source
                    .file
                    .as_deref()
                    .context("settings_page_data dynamic source requires `file`")?;
                let content = fs::read_to_string(path)
                    .with_context(|| format!("failed to read dynamic source {path}"))?;
                let keys = extract_page_data_keys(&content)
                    .with_context(|| format!("failed to parse page data {path}"))?;
                keys.into_iter()
                    .map(|key| (key, vec![path.replace('\\', "/")]))
                    .collect()
            }
            "settings_enum_labels" => {
                if enum_sources.is_none() {
                    enum_sources = Some(extract_enum_sources(allowlist)?);
                }
                enum_sources.clone().unwrap_or_default()
            }
            "action_registry" => {
                let paths = if allowlist.action_source_paths.is_empty() {
                    vec![PathBuf::from("crates")]
                } else {
                    allowlist
                        .action_source_paths
                        .iter()
                        .map(PathBuf::from)
                        .collect()
                };
                extract_action_keys(&paths)?
            }
            other => bail!(
                "unknown dynamic key extractor `{other}` in source `{}`",
                source.id
            ),
        };
        let target = if source.optional {
            &mut dynamic.optional
        } else {
            &mut dynamic.required
        };
        for (key, files) in &extracted {
            insert_paths(target, resource_key(&source.namespace, key), files);
        }
        sources_by_id.insert(source.id.clone(), extracted);
    }

    for lookup in &allowlist.dynamic_lookups {
        if !lookup.fallback {
            continue;
        }
        for source_id in &lookup.keys_from {
            let Some(extracted) = sources_by_id.get(source_id) else {
                bail!(
                    "dynamic lookup {}::{} references unknown source `{source_id}`",
                    lookup.file,
                    lookup.function
                );
            };
            for (key, files) in extracted {
                insert_paths(
                    &mut dynamic.optional,
                    resource_key(&lookup.namespace, key),
                    files,
                );
            }
        }
    }

    Ok(dynamic)
}

fn validate_allowlist(allowlist: &Allowlist) -> Vec<String> {
    let mut errors = Vec::new();
    let mut source_ids: HashMap<&str, &DynamicSource> = HashMap::new();
    for source in &allowlist.dynamic_sources {
        if source.id.trim().is_empty() {
            errors.push("dynamic source has an empty id".to_owned());
        } else if source_ids.insert(source.id.as_str(), source).is_some() {
            errors.push(format!("duplicate dynamic source id `{}`", source.id));
        }
        if source.namespace.trim().is_empty() {
            errors.push(format!("dynamic source `{}` has an empty namespace", source.id));
        }
        if source.reason.trim().is_empty() {
            errors.push(format!("dynamic source `{}` is missing a reason", source.id));
        }
        match source.extractor.as_str() {
            "settings_page_data" => {
                if source.file.as_deref().is_none_or(str::is_empty) {
                    errors.push(format!(
                        "dynamic source `{}` uses settings_page_data without a file",
                        source.id
                    ));
                }
            }
            "settings_enum_labels" => {}
            "action_registry" => {}
            other => errors.push(format!(
                "dynamic source `{}` uses unknown extractor `{other}`",
                source.id
            )),
        }
    }
    for path in &allowlist.action_source_paths {
        if path.trim().is_empty() {
            errors.push("action_source_paths contains an empty path".to_owned());
        }
    }

    for lookup in &allowlist.dynamic_lookups {
        let label = format!("{}::{} ({})", lookup.file, lookup.function, lookup.namespace);
        if lookup.file.trim().is_empty()
            || lookup.function.trim().is_empty()
            || lookup.namespace.trim().is_empty()
        {
            errors.push("dynamic lookup has an empty file, function, or namespace".to_owned());
        }
        if lookup.reason.trim().is_empty() {
            errors.push(format!("dynamic lookup {label} is missing a reason"));
        }
        if lookup.keys_from.is_empty() {
            errors.push(format!(
                "dynamic lookup {label} must reference at least one dynamic source"
            ));
        }
        for source_id in &lookup.keys_from {
            match source_ids.get(source_id.as_str()) {
                Some(source) => {
                    if !lookup.fallback && source.namespace != lookup.namespace {
                        errors.push(format!(
                            "dynamic lookup {label} uses source `{source_id}` from namespace `{}`; mark it fallback or align namespaces",
                            source.namespace
                        ));
                    }
                }
                None => errors.push(format!(
                    "dynamic lookup {label} references unknown source `{source_id}`"
                )),
            }
        }
    }
    errors
}

fn validate_dynamic_calls(
    allowlist: &Allowlist,
    calls: &[(String, DynamicCall)],
    check_stale: bool,
) -> Vec<String> {
    let mut errors = Vec::new();
    let mut matched_lookups = vec![false; allowlist.dynamic_lookups.len()];
    for (file, call) in calls {
        let Some(namespace) = call.namespace.as_deref() else {
            errors.push(format!(
                "unresolved dynamic translation namespace at {file}::{}: {}",
                call.function, call.call
            ));
            continue;
        };
        let found = allowlist
            .dynamic_lookups
            .iter()
            .enumerate()
            .find(|(_, lookup)| {
                lookup.file == *file
                    && lookup.function == call.function
                    && lookup.namespace == namespace
            });
        match found {
            Some((index, _)) => matched_lookups[index] = true,
            None => errors.push(format!(
                "unregistered dynamic translation call at {file}::{} ({namespace}): {}",
                call.function, call.call
            )),
        }
    }
    if check_stale {
        for (lookup, matched) in allowlist.dynamic_lookups.iter().zip(matched_lookups) {
            if !matched {
                errors.push(format!(
                    "stale dynamic lookup declaration {}::{} ({})",
                    lookup.file, lookup.function, lookup.namespace
                ));
            }
        }
    }
    errors
}

fn find_unused_keys(
    resource: &HashMap<String, String>,
    keys: &BTreeMap<String, Vec<String>>,
    dynamic_keys: &DynamicKeys,
) -> Vec<String> {
    let mut used: HashSet<&str> = keys.keys().map(String::as_str).collect();
    used.extend(dynamic_keys.required.keys().map(String::as_str));
    used.extend(dynamic_keys.optional.keys().map(String::as_str));

    let mut unused: Vec<String> = resource
        .keys()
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

#[cfg(test)]
mod tests {
    use super::{
        Allowlist, DynamicCall, DynamicKeys, DynamicLookup, DynamicSource, Token,
        enum_labels_from_tokens, extract_actions_from_source, extract_keys_from_source,
        extract_page_data_keys, extract_source, find_missing_keys, find_unused_keys,
        humanize_action_name,
        manual_variant_names_from_tokens, registered_dropdown_types, tokenize_rust,
        validate_allowlist, validate_dynamic_calls,
    };

    fn sorted(mut keys: Vec<String>) -> Vec<String> {
        keys.sort();
        keys
    }

    #[test]
    fn extracts_literals_across_continuations_raw_strings_and_nested_macros() {
        let source = r####"
fn sample() {
    let _ = i18n::tr!(
        "Paste a GitHub .md URL. \
         For private files."
    );
    let _ = tr!(
        r#"Raw "quoted" key"#
    );
    let _ = tr!("Hello {name}", name = tr!("Zed"));
    let _ = trc!("menu", "Open");
    let _ = tr!(ctxt = "settings", "Raw \"escape\"\nline");
    let _ = tr!(r##"Raw # hash "key""##);
    let _ = "tr!(\"inside a plain string\")";
    let _ = b"tr!(\"inside a byte string\")";
    // tr!("inside a line comment")
    /* nested /* tr!("inside a block comment") */ still a comment */
    let _ = ('!', "x");
}
"####;

        let keys = sorted(extract_keys_from_source(source).expect("fixture should tokenize"));
        let expected = sorted(vec![
            "Paste a GitHub .md URL. For private files.".to_owned(),
            "Raw \"quoted\" key".to_owned(),
            "Hello {name}".to_owned(),
            "Zed".to_owned(),
            format!("menu{}Open", super::KEY_SEPARATOR),
            format!(
                "settings{}Raw \"escape\"\nline",
                super::KEY_SEPARATOR
            ),
            "Raw # hash \"key\"".to_owned(),
        ]);
        assert_eq!(keys, expected);
    }

    #[test]
    fn extracts_literal_runtime_function_keys_outside_tests() {
        let source = r#"
fn runtime() {
    let _ = translate_runtime("Common Runtime Key");
    let _ = i18n::tr_dyn("Dynamic Runtime Key");
    let _ = translate_runtime_in("settings", "Settings Runtime Key");
    let _ = tr_dyn_in("menu", "Menu Runtime Key");
    let _ = translate_action_label("editor: backspace");
    let _ = translate_runtime_in("settings", runtime_value);
}

#[cfg(test)]
mod tests {
    #[test]
    fn fallback() {
        assert_eq!(translate_runtime("Definitely Missing For Test"), None);
        assert_eq!(
            translate_action_label("unknown: missing").as_ref(),
            "unknown: missing"
        );
    }
}
"#;

        let keys = sorted(extract_keys_from_source(source).expect("fixture should tokenize"));
        let expected = sorted(vec![
            "Common Runtime Key".to_owned(),
            "Dynamic Runtime Key".to_owned(),
            format!("settings{}Settings Runtime Key", super::KEY_SEPARATOR),
            format!("menu{}Menu Runtime Key", super::KEY_SEPARATOR),
            format!("action{}editor: backspace", super::KEY_SEPARATOR),
        ]);
        assert_eq!(keys, expected);
    }

    #[test]
    fn tokenizes_nested_comments_and_character_literals() {
        let tokens = tokenize_rust(
            r###"/* outer /* inner */ tr!("hidden") */ 'a' '\'' '\u{1F600}' r#"raw "text""# b"bytes" r#type"###,
        )
        .expect("fixture should tokenize");
        assert!(matches!(
            tokens.as_slice(),
            [
                Token::OtherLiteral,
                Token::OtherLiteral,
                Token::OtherLiteral,
                Token::StringLiteral(raw),
                Token::OtherLiteral,
                Token::Ident(raw_ident),
            ] if raw == "raw \"text\"" && raw_ident == "type"
        ));
    }

    #[test]
    fn extracts_dropdown_enum_labels_and_discriminants() {
        let source = r#"
#[derive(strum::VariantArray, strum::VariantNames)]
pub enum Sample {
    #[strum(serialize = "Prefer LF")]
    PreferLf,
    #[default]
    Auto,
}

#[derive(strum::EnumDiscriminants)]
#[strum_discriminants(derive(strum::VariantArray, strum::VariantNames))]
pub enum Theme {
    Static(String),
    Dynamic { mode: u8 },
}

pub enum Manual {
    A,
    B,
}

impl strum::VariantNames for Manual {
    const VARIANTS: &'static [&'static str] = &["First", "Second"];
}

pub enum Unrelated {
    Ignored,
}

fn register(builder: Builder) {
    builder
        .add_basic_renderer::<settings::Sample>(render_dropdown)
        .add_basic_renderer::<settings::ThemeDiscriminants>(render_dropdown)
        .add_basic_renderer::<bool>(render_toggle);
}
"#;
        let tokens = tokenize_rust(source).expect("fixture should tokenize");
        let mut labels = std::collections::BTreeMap::new();
        for (name, variants) in enum_labels_from_tokens(&tokens).expect("enums should parse") {
            labels.insert(name, variants);
        }
        for (name, variants) in
            manual_variant_names_from_tokens(&tokens).expect("manual impl should parse")
        {
            labels.insert(name, variants);
        }

        assert_eq!(
            labels.get("Sample").map(Vec::as_slice),
            Some(&["Prefer LF".to_owned(), "Auto".to_owned()][..])
        );
        assert_eq!(
            labels.get("ThemeDiscriminants").map(Vec::as_slice),
            Some(&["Static".to_owned(), "Dynamic".to_owned()][..])
        );
        assert_eq!(
            labels.get("Manual").map(Vec::as_slice),
            Some(&["First".to_owned(), "Second".to_owned()][..])
        );
        assert!(!labels.contains_key("Unrelated"));
        assert_eq!(
            registered_dropdown_types(&tokens),
            vec!["Sample".to_owned(), "ThemeDiscriminants".to_owned()]
        );
    }

    #[test]
    fn extracts_page_data_fields_including_some_descriptions() {
        let source = r####"
fn page() {
    let _ = SettingItem {
        title: "Direct Title",
        description: "Direct description",
    };
    let _ = SubPageLink {
        title: "Converted Title".into(),
        description: Some(
            "Multiline
Some description"
                .into(),
        ),
    };
    let _ = ActionLink {
        title: Some("Action Title".into()),
        description: Some("Single line Some description".into()),
        button_text: "Button Is Not A Lookup Key".into(),
    };
    let _ = SettingsPageItem::SectionHeader("Section Title");
    let _ = SettingItem {
        title: language_name,
        description: None,
    };
    let _ = SettingItem {
        title: "Computed",
        description: {
            static DESCRIPTION: OnceLock<&'static str> = OnceLock::new();
            DESCRIPTION.get_or_init(|| format!("computed {}", 1)).as_str()
        },
    };
}
"####;
        assert_eq!(
            sorted(extract_page_data_keys(source).expect("page data fixture parses")),
            sorted(vec![
                "Direct Title".to_owned(),
                "Direct description".to_owned(),
                "Converted Title".to_owned(),
                "Multiline\nSome description".to_owned(),
                "Action Title".to_owned(),
                "Single line Some description".to_owned(),
                "Section Title".to_owned(),
                "Computed".to_owned(),
                "Button Is Not A Lookup Key".to_owned(),
            ])
        );
    }

    #[test]
    fn reports_variable_runtime_translation_calls_with_resolved_namespaces() {
        let source = r#"
const SETTINGS_ENUM_NAMESPACE: &str = "settings_enum";

fn settings_text(source: &str) {
    let _ = translate_runtime_in("settings", source);
    let _ = translate_runtime(source);
}

fn translated_enum_label(source: &str) {
    let _ = translate_runtime_in(SETTINGS_ENUM_NAMESPACE, source);
    let _ = translate_runtime(source);
}

fn actions(search_name: &str) {
    let _ = translate_action_label(&search_name);
}

fn literals() {
    let _ = translate_action_label("editor: backspace");
    let _ = translate_runtime("Literal Common Key");
    let _ = tr_dyn_in("menu", "Literal Menu Key");
}
"#;
        let extracted = extract_source(source).expect("fixture should tokenize");
        assert_eq!(
            sorted(extracted.keys),
            sorted(vec![
                format!("action{}editor: backspace", super::KEY_SEPARATOR),
                "Literal Common Key".to_owned(),
                format!("menu{}Literal Menu Key", super::KEY_SEPARATOR),
            ])
        );
        let calls: Vec<_> = extracted
            .dynamic_calls
            .iter()
            .map(|call| {
                (
                    call.function.as_str(),
                    call.namespace.as_deref(),
                    call.call.starts_with("translate_"),
                )
            })
            .collect();
        assert_eq!(
            calls,
            vec![
                ("settings_text", Some("settings"), true),
                ("settings_text", Some("$common"), true),
                ("translated_enum_label", Some("settings_enum"), true),
                ("translated_enum_label", Some("$common"), true),
                ("actions", Some("action"), true),
            ]
        );
    }

    #[test]
    fn dynamic_lookup_validation_requires_registered_call_sites_and_reasons() {
        let allowlist = Allowlist {
            dynamic_sources: vec![
                DynamicSource {
                    id: "pages".to_owned(),
                    namespace: "settings".to_owned(),
                    extractor: "settings_page_data".to_owned(),
                    file: Some("crates/settings_ui/src/page_data.rs".to_owned()),
                    optional: false,
                    reason: "settings page labels".to_owned(),
                },
                DynamicSource {
                    id: "actions".to_owned(),
                    namespace: "action".to_owned(),
                    extractor: "action_registry".to_owned(),
                    file: None,
                    optional: false,
                    reason: "action declarations".to_owned(),
                },
            ],
            dynamic_lookups: vec![
                DynamicLookup {
                    file: "crates/settings_ui/src/settings_ui.rs".to_owned(),
                    function: "settings_text".to_owned(),
                    namespace: "settings".to_owned(),
                    keys_from: vec!["pages".to_owned()],
                    fallback: false,
                    reason: "settings namespace lookup".to_owned(),
                },
                DynamicLookup {
                    file: "crates/command_palette/src/command_palette.rs".to_owned(),
                    function: "new".to_owned(),
                    namespace: "action".to_owned(),
                    keys_from: vec!["actions".to_owned()],
                    fallback: false,
                    reason: "action registry lookup".to_owned(),
                },
            ],
            action_source_paths: vec!["crates".to_owned()],
            ..Default::default()
        };
        assert!(validate_allowlist(&allowlist).is_empty());

        let missing_reason = Allowlist {
            dynamic_lookups: vec![DynamicLookup {
                file: "crates/settings_ui/src/settings_ui.rs".to_owned(),
                function: "settings_text".to_owned(),
                namespace: "settings".to_owned(),
                keys_from: vec!["pages".to_owned()],
                fallback: false,
                reason: " ".to_owned(),
            }],
            ..Default::default()
        };
        let errors = validate_allowlist(&missing_reason);
        assert!(
            errors.iter().any(|error| error.contains("missing a reason")),
            "{errors:?}"
        );
        let unbacked_action = Allowlist {
            dynamic_lookups: vec![DynamicLookup {
                file: "crates/command_palette/src/command_palette.rs".to_owned(),
                function: "new".to_owned(),
                namespace: "action".to_owned(),
                keys_from: Vec::new(),
                fallback: false,
                reason: "cannot bypass the action registry".to_owned(),
            }],
            ..Default::default()
        };
        assert!(
            validate_allowlist(&unbacked_action)
                .iter()
                .any(|error| error.contains("must reference at least one dynamic source"))
        );

        let calls = vec![
            (
                "crates/settings_ui/src/settings_ui.rs".to_owned(),
                DynamicCall {
                    function: "settings_text".to_owned(),
                    namespace: Some("settings".to_owned()),
                    call: "translate_runtime_in(\"settings\", source)".to_owned(),
                },
            ),
            (
                "crates/command_palette/src/command_palette.rs".to_owned(),
                DynamicCall {
                    function: "new".to_owned(),
                    namespace: Some("action".to_owned()),
                    call: "translate_action_label(&search_name)".to_owned(),
                },
            ),
        ];
        assert!(validate_dynamic_calls(&allowlist, &calls, true).is_empty());

        let mut calls_with_unregistered = calls.clone();
        calls_with_unregistered.push((
            "crates/new_ui/src/view.rs".to_owned(),
            DynamicCall {
                function: "title".to_owned(),
                namespace: Some("settings".to_owned()),
                call: "translate_runtime_in(\"settings\", dynamic_title)".to_owned(),
            },
        ));
        let errors = validate_dynamic_calls(&allowlist, &calls_with_unregistered, true);
        assert_eq!(errors.len(), 1);
        assert!(errors[0].contains("unregistered dynamic translation call"));

        let stale = validate_dynamic_calls(&allowlist, &calls[..1], true);
        assert!(
            stale
                .iter()
                .any(|error| error.contains("stale dynamic lookup declaration"))
        );
        assert!(validate_dynamic_calls(&allowlist, &calls[..1], false).is_empty());
    }

    #[test]
    fn unused_check_requires_action_registry_coverage_without_exemptions() {
        let resource: std::collections::HashMap<String, String> = [
            (format!("settings{}Title", super::KEY_SEPARATOR), "标题".to_owned()),
            (format!("settings{}Missing", super::KEY_SEPARATOR), "缺失".to_owned()),
            ("Common Fallback".to_owned(), "公共回退".to_owned()),
            (
                format!("action{}editor: backspace", super::KEY_SEPARATOR),
                "编辑器：退格".to_owned(),
            ),
        ]
        .into_iter()
        .collect();
        let mut dynamic = DynamicKeys {
            required: [(
                format!("settings{}Title", super::KEY_SEPARATOR),
                vec!["page_data.rs".to_owned()],
            ), (
                format!("action{}editor: backspace", super::KEY_SEPARATOR),
                vec!["actions.rs".to_owned()],
            )]
            .into_iter()
            .collect(),
            optional: [(
                "Common Fallback".to_owned(),
                vec!["page_data.rs".to_owned()],
            )]
            .into_iter()
            .collect(),
        };
        let unused = find_unused_keys(&resource, &std::collections::BTreeMap::new(), &dynamic);
        assert_eq!(
            unused,
            vec![format!("settings{}Missing", super::KEY_SEPARATOR)]
        );

        dynamic
            .required
            .remove(&format!("action{}editor: backspace", super::KEY_SEPARATOR));
        let unused = find_unused_keys(&resource, &std::collections::BTreeMap::new(), &dynamic);
        assert!(unused.contains(&format!(
            "action{}editor: backspace",
            super::KEY_SEPARATOR
        )));

        dynamic.required.insert(
            format!("action{}editor: backspace", super::KEY_SEPARATOR),
            vec!["actions.rs".to_owned()],
        );
        let mut resource_without_action = resource.clone();
        resource_without_action.remove(&format!(
            "action{}editor: backspace",
            super::KEY_SEPARATOR
        ));
        let missing = find_missing_keys(
            &std::collections::BTreeMap::new(),
            &dynamic,
            &resource_without_action,
        );
        assert!(
            missing
                .iter()
                .any(|entry| entry.contains("action") && entry.contains("editor: backspace")),
            "missing action translations must be reported: {missing:?}"
        );
    }

    #[test]
    fn extracts_humanized_action_keys_from_actions_macro_and_derive() {
        let source = r#"
actions!(editor, [
    MoveUp,
    #[action(name = "Toggle")] ToggleFocus,
    #[action(no_register)] HiddenAction,
]);
actions!([NamespaceLess]);

#[derive(Clone, PartialEq, Action)]
#[action(namespace = agent, name = "OpenGlobalAGENTS.mdRules")]
struct OpenGlobal;

#[derive(gpui::Action)]
#[action(namespace = zed, no_register)]
struct HiddenDerive;

#[derive(Action)]
struct NoNamespaceAction;
"#;
        assert_eq!(
            extract_actions_from_source(source)
                .expect("action fixture tokenizes")
                .into_iter()
                .collect::<Vec<_>>(),
            vec![
                "NamespaceLess".to_owned(),
                "NoNamespaceAction".to_owned(),
                "agent::OpenGlobalAGENTS.mdRules".to_owned(),
                "editor::MoveUp".to_owned(),
                "editor::Toggle".to_owned(),
            ]
        );
        assert_eq!(
            humanize_action_name("agent::OpenGlobalAGENTS.mdRules"),
            "agent: open global AGENTS.md rules"
        );
        assert_eq!(
            humanize_action_name("editor::MoveUp"),
            "editor: move up"
        );
        assert_eq!(
            humanize_action_name("go_to_line::Deploy"),
            "go to line: deploy"
        );
    }
}
