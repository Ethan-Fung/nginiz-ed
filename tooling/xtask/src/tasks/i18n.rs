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
    /// Files registering settings dropdown renderers with `add_basic_renderer`.
    #[serde(default)]
    enum_registration_files: Vec<String>,
    /// Files or directories defining the enums rendered by settings dropdowns.
    #[serde(default)]
    enum_definition_files: Vec<String>,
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
        println!(
            "i18n check passed: {} keys scanned ({} missing, {} untranslated, {} placeholder mismatches, {} duplicate, {} unused, {} hardcoded)",
            keys.len() + dynamic_keys.len(),
            missing.len(),
            untranslated.len(),
            placeholder_mismatches.len(),
            duplicates.len(),
            unused.len(),
            hardcoded.len()
        );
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

            let mut matched = extract_keys_from_source(&source)
                .with_context(|| format!("failed to scan Rust source {}", file.display()))?;
            matched.sort();
            matched.dedup();
            for key in matched {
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

fn extract_keys_from_source(source: &str) -> Result<Vec<String>> {
    let tokens = tokenize_rust(source)?;
    let mut keys = Vec::new();
    let test_ranges = cfg_test_ranges(&tokens);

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
        runtime_function_keys(name, &tokens[index + 2..close], &mut keys);
    }

    Ok(keys)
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

fn runtime_function_keys(name: &str, arguments: &[Token], keys: &mut Vec<String>) {
    match name {
        "translate_runtime" | "translate_dynamic" | "tr_dyn" => {
            if let Some(Token::StringLiteral(source)) = arguments.first() {
                keys.push(source.clone());
            }
        }
        "translate_action" | "translate_action_label" => {
            if let Some(Token::StringLiteral(source)) = arguments.first() {
                keys.push(format!("action{KEY_SEPARATOR}{source}"));
            }
        }
        "translate_in" | "translate_runtime_in" | "translate_dynamic_in" | "tr_dyn_in" => {
            if arguments.len() >= 3 && is_punct(&arguments[1], ',') {
                if let (Token::StringLiteral(namespace), Token::StringLiteral(source)) =
                    (&arguments[0], &arguments[2])
                {
                    keys.push(format!("{namespace}{KEY_SEPARATOR}{source}"));
                }
            }
        }
        _ => {}
    }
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

fn extract_enum_keys(allowlist: &Allowlist) -> Result<BTreeMap<String, Vec<String>>> {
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
            let entry = keys
                .entry(format!("settings_enum{KEY_SEPARATOR}{label}"))
                .or_default();
            if !entry.contains(definition_file) {
                entry.push(definition_file.clone());
            }
        }
    }
    Ok(keys)
}

/// Keys that reach a namespace through data structures or runtime lookup instead
/// of a literal argument at the call site.
///
/// Settings pages keep their English titles and descriptions in `page_data.rs`
/// and pass them to `translate_runtime_in("settings", ...)`. Settings dropdown
/// labels come from `strum::VariantNames` and are looked up in `settings_enum`.
/// The strict unused-key check must count both sets as used, otherwise page
/// translations and enum labels would be reported as dead weight.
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
            insert_settings_dynamic_key(&mut keys, path, &captures[1]);
        }
        for captures in section_pattern.captures_iter(&source) {
            insert_settings_dynamic_key(&mut keys, path, &captures[1]);
        }
    }

    for (key, paths) in extract_enum_keys(allowlist)? {
        let entry = keys.entry(key).or_default();
        for path in paths {
            if !entry.contains(&path) {
                entry.push(path);
            }
        }
    }

    Ok(keys)
}

fn insert_settings_dynamic_key(
    keys: &mut BTreeMap<String, Vec<String>>,
    path: &str,
    escaped: &str,
) {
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

#[cfg(test)]
mod tests {
    use super::{
        Token, enum_labels_from_tokens, extract_keys_from_source,
        manual_variant_names_from_tokens, registered_dropdown_types, tokenize_rust,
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
}
