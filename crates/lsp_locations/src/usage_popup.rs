use std::{cell::RefCell, ops::Range, rc::Rc, sync::Arc};

use collections::{HashMap, HashSet};
use editor::{
    Anchor, Editor, EditorSettings, MultiBuffer, RowExt as _, RowHighlightOptions, ToOffset as _,
    actions::FindAllReferences,
    display_map::{HighlightKey, ToDisplayPoint as _},
};
use fuzzy::StringMatchCandidate;
use gpui::{
    Action as _, AnyElement, App, AppContext, AsyncWindowContext, ClickEvent, Context,
    DismissEvent, Div, Entity, EntityId, EventEmitter, FocusHandle, Focusable, Global, IntoElement,
    ParentElement, SharedString, Styled, Subscription, Task, WeakEntity, Window, div, prelude::*,
};
use language::{Buffer, BufferSnapshot, Capability, SymbolKind};
use picker::{
    ErasedEditor, MatchLocation, Picker, PickerDelegate, PreviewBackend, PreviewLayout,
    PreviewSource, PreviewUpdate,
};
use project::{
    DocumentSymbol, Location, LocationLink, Project, ProjectPath, ReferencesWithErrors,
    lsp_store::BufferSemanticTokens,
};
use settings::{FindAllReferencesLocation, Settings as _};
use text::{Anchor as BufferAnchor, Point as BufferPoint};
use ui::{
    Color, Divider, IconButton, IconName, IconSize, Label, LabelSize, ListItem, ListItemSpacing,
    Tooltip, prelude::*,
};
use util::ResultExt as _;
use workspace::{ModalView, item::ItemSettings};

gpui::actions!(lsp_locations, [PreviousUsage, NextUsage]);

#[derive(Clone)]
struct UsageLocation {
    buffer: Entity<Buffer>,
    anchor_range: Range<BufferAnchor>,
    offset_range: Range<usize>,
}

#[derive(Clone)]
struct UsageFile {
    path: ProjectPath,
    buffer: Entity<Buffer>,
    usages: Vec<UsageLocation>,
}

#[derive(Clone)]
struct UsageSymbolInfo {
    name: SharedString,
    kind: UsageSymbolType,
}

#[derive(Clone)]
struct UsageData {
    title: SharedString,
    files: Vec<UsageFile>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum UsageSymbolType {
    File,
    Module,
    Namespace,
    Package,
    Class,
    Method,
    Property,
    Field,
    Constructor,
    Enum,
    Interface,
    Function,
    Variable,
    LocalVariable,
    Parameter,
    Constant,
    String,
    Number,
    Boolean,
    Array,
    Object,
    Key,
    Null,
    EnumMember,
    Struct,
    Event,
    Operator,
    TypeParameter,
    Symbol,
}

impl UsageSymbolType {
    fn from_semantic_token(name: &str) -> Option<Self> {
        let name = name.to_ascii_lowercase();
        Some(match name.as_str() {
            "file" => Self::File,
            "module" => Self::Module,
            "namespace" => Self::Namespace,
            "package" => Self::Package,
            "class" => Self::Class,
            "method" => Self::Method,
            "property" | "field" => Self::Field,
            "constructor" => Self::Constructor,
            "enum" => Self::Enum,
            "interface" => Self::Interface,
            "function" => Self::Function,
            "variable" => Self::LocalVariable,
            "parameter" => Self::Parameter,
            "constant" => Self::Constant,
            "string" => Self::String,
            "number" => Self::Number,
            "boolean" => Self::Boolean,
            "array" => Self::Array,
            "object" => Self::Object,
            "key" => Self::Key,
            "null" => Self::Null,
            "enummember" => Self::EnumMember,
            "struct" => Self::Struct,
            "event" => Self::Event,
            "operator" => Self::Operator,
            "typeparameter" => Self::TypeParameter,
            _ => return None,
        })
    }

    fn from_symbol_kind(kind: SymbolKind) -> Self {
        match kind {
            SymbolKind::File => Self::File,
            SymbolKind::Module => Self::Module,
            SymbolKind::Namespace => Self::Namespace,
            SymbolKind::Package => Self::Package,
            SymbolKind::Class => Self::Class,
            SymbolKind::Method => Self::Method,
            SymbolKind::Property => Self::Property,
            SymbolKind::Field => Self::Field,
            SymbolKind::Constructor => Self::Constructor,
            SymbolKind::Enum => Self::Enum,
            SymbolKind::Interface => Self::Interface,
            SymbolKind::Function => Self::Function,
            SymbolKind::Variable => Self::Variable,
            SymbolKind::Constant => Self::Constant,
            SymbolKind::String => Self::String,
            SymbolKind::Number => Self::Number,
            SymbolKind::Boolean => Self::Boolean,
            SymbolKind::Array => Self::Array,
            SymbolKind::Object => Self::Object,
            SymbolKind::Key => Self::Key,
            SymbolKind::Null => Self::Null,
            SymbolKind::EnumMember => Self::EnumMember,
            SymbolKind::Struct => Self::Struct,
            SymbolKind::Event => Self::Event,
            SymbolKind::Operator => Self::Operator,
            SymbolKind::TypeParameter => Self::TypeParameter,
        }
    }

    fn label(self) -> SharedString {
        match self {
            Self::File => i18n::tr!("File"),
            Self::Module => i18n::tr!("Module"),
            Self::Namespace => i18n::tr!("Namespace"),
            Self::Package => i18n::tr!("Package"),
            Self::Class => i18n::tr!("Class"),
            Self::Method => i18n::tr!("Method"),
            Self::Property => i18n::tr!("Property"),
            Self::Field => i18n::tr!("Field"),
            Self::Constructor => i18n::tr!("Constructor"),
            Self::Enum => i18n::tr!("Enum"),
            Self::Interface => i18n::tr!("Interface"),
            Self::Function => i18n::tr!("Function"),
            Self::Variable => i18n::tr!("Variable"),
            Self::LocalVariable => i18n::tr!("Local Variable"),
            Self::Parameter => i18n::tr!("Parameter"),
            Self::Constant => i18n::tr!("Constant"),
            Self::String => i18n::tr!("String"),
            Self::Number => i18n::tr!("Number"),
            Self::Boolean => i18n::tr!("Boolean"),
            Self::Array => i18n::tr!("Array"),
            Self::Object => i18n::tr!("Object"),
            Self::Key => i18n::tr!("Key"),
            Self::Null => i18n::tr!("Null"),
            Self::EnumMember => i18n::tr!("Enum Member"),
            Self::Struct => i18n::tr!("Struct"),
            Self::Event => i18n::tr!("Event"),
            Self::Operator => i18n::tr!("Operator"),
            Self::TypeParameter => i18n::tr!("Type Parameter"),
            Self::Symbol => i18n::tr!("Symbol"),
        }
    }
}

struct UsageTaskSlot {
    generation: u64,
    task: Task<()>,
}

#[derive(Default)]
struct UsageQueryState {
    next_generation: u64,
    latest: HashMap<EntityId, u64>,
    tasks: HashMap<EntityId, UsageTaskSlot>,
    editors: HashMap<EntityId, WeakEntity<Editor>>,
}

impl Global for UsageQueryState {}

impl UsageQueryState {
    fn begin_query(&mut self, editor: &Entity<Editor>) -> (u64, Vec<Task<()>>) {
        let mut retired_tasks = self.prune_released_editors();
        let editor_id = editor.entity_id();
        self.next_generation = self.next_generation.wrapping_add(1);
        if self.next_generation == 0 {
            self.next_generation = 1;
        }
        self.latest.insert(editor_id, self.next_generation);
        self.editors.insert(editor_id, editor.downgrade());
        if let Some(previous) = self.tasks.remove(&editor_id) {
            retired_tasks.push(previous.task);
        }
        (self.next_generation, retired_tasks)
    }

    fn attach_task(&mut self, editor_id: EntityId, generation: u64, task: Task<()>) {
        if self.latest.get(&editor_id).copied() == Some(generation) {
            self.tasks
                .insert(editor_id, UsageTaskSlot { generation, task });
        } else {
            // The query was superseded before its task was registered.
            drop(task);
        }
    }

    fn finish_query(&mut self, editor_id: EntityId, generation: u64) -> Option<Task<()>> {
        if self.latest.get(&editor_id).copied() != Some(generation) {
            return None;
        }
        if self
            .tasks
            .get(&editor_id)
            .is_none_or(|slot| slot.generation != generation)
        {
            return None;
        }
        self.latest.remove(&editor_id);
        self.editors.remove(&editor_id);
        self.tasks.remove(&editor_id).map(|slot| slot.task)
    }

    fn retire_editors(&mut self, editor_ids: impl IntoIterator<Item = EntityId>) -> Vec<Task<()>> {
        let mut retired_tasks = Vec::new();
        for editor_id in editor_ids {
            self.latest.remove(&editor_id);
            self.editors.remove(&editor_id);
            if let Some(slot) = self.tasks.remove(&editor_id) {
                retired_tasks.push(slot.task);
            }
        }
        retired_tasks
    }

    fn prune_released_editors(&mut self) -> Vec<Task<()>> {
        let released_editor_ids = self
            .editors
            .iter()
            .filter(|(_, editor)| editor.upgrade().is_none())
            .map(|(&editor_id, _)| editor_id)
            .collect::<Vec<_>>();
        self.retire_editors(released_editor_ids)
    }
}

fn is_current_usage_query(
    editor_id: EntityId,
    generation: u64,
    cx: &mut AsyncWindowContext,
) -> bool {
    cx.update(|_, cx| {
        cx.default_global::<UsageQueryState>()
            .latest
            .get(&editor_id)
            .copied()
            == Some(generation)
    })
    .unwrap_or(false)
}

fn close_usage_popup(workspace: &mut workspace::Workspace, window: &mut Window, cx: &mut App) {
    if workspace.active_modal::<UsagePopup>(cx).is_some() {
        workspace.hide_modal(window, cx);
    }
}

fn clear_usage_tooltip(editor: &WeakEntity<Editor>, cx: &mut AsyncWindowContext) {
    editor
        .update(cx, |editor, cx| editor.clear_usage_tooltip(cx))
        .log_err();
}

fn combine_reference_errors(context: &str, errors: Vec<anyhow::Error>) -> anyhow::Error {
    let messages = errors
        .into_iter()
        .map(|error| format!("{error:#}"))
        .collect::<Vec<_>>()
        .join("; ");
    anyhow::anyhow!("{context}: {messages}")
}

/// Entry point for `FindAllReferences`. Returns `false` when the editor cannot
/// handle the action and the normal editor handler should run.
pub(crate) fn find_usages(editor: &WeakEntity<Editor>, window: &mut Window, cx: &mut App) -> bool {
    let Some(editor) = editor.upgrade() else {
        return false;
    };
    if !editor.read(cx).lsp_data_enabled() {
        return false;
    }
    let Some(workspace) = editor.read(cx).workspace() else {
        return false;
    };
    let project = workspace.read(cx).project().clone();
    let Some((buffer, head, tooltip_anchor)) = editor.read_with(cx, |editor, cx| {
        let selection = editor.selections.newest_anchor();
        let multi_buffer = editor.buffer().read(cx);
        let snapshot = multi_buffer.snapshot(cx);
        let head = selection.map(|anchor| anchor.to_offset(&snapshot)).head();
        let (buffer, head) = multi_buffer.text_anchor_for_position(head, cx)?;
        Some((buffer, head, selection.head()))
    }) else {
        return false;
    };

    let editor_id = editor.entity_id();
    let buffer_version = buffer.read(cx).version();
    let (generation, retired_tasks) = cx.default_global::<UsageQueryState>().begin_query(&editor);
    drop(retired_tasks);

    let references = project.update(cx, |project, cx| {
        project.references_with_errors(&buffer, head, cx)
    });
    let show_in_multibuffer = EditorSettings::get_global(cx).find_all_references_location
        == FindAllReferencesLocation::MultiBuffer;
    let workspace = workspace.downgrade();
    let editor = editor.downgrade();

    let task = editor
        .update(cx, |_, cx| {
            cx.spawn_in(window, async move |editor, cx| {
                async {
                    let is_latest = |cx: &mut AsyncWindowContext| {
                        is_current_usage_query(editor_id, generation, cx)
                            && cx
                                .update(|_, cx| buffer.read(cx).version() == buffer_version)
                                .unwrap_or(false)
                    };
                    let references = match references.await {
                        Ok(Some(references)) => references,
                        Ok(None) => ReferencesWithErrors::default(),
                        Err(error) => {
                            if is_latest(cx) {
                                clear_usage_tooltip(&editor, cx);
                                workspace
                                    .update_in(cx, |workspace, window, cx| {
                                        close_usage_popup(workspace, window, cx);
                                        workspace.show_error(error, cx);
                                    })
                                    .log_err();
                            }
                            return;
                        }
                    };
                    if !is_latest(cx) {
                        return;
                    }
                    clear_usage_tooltip(&editor, cx);
                    let ReferencesWithErrors {
                        locations: reference_locations,
                        errors: reference_errors,
                    } = references;
                    if reference_locations.is_empty() && !reference_errors.is_empty() {
                        let error =
                            combine_reference_errors("Failed to find references", reference_errors);
                        workspace
                            .update_in(cx, |workspace, window, cx| {
                                close_usage_popup(workspace, window, cx);
                                workspace.show_error(error, cx);
                            })
                            .log_err();
                        return;
                    }
                    if reference_locations.is_empty() {
                        workspace
                            .update_in(cx, |workspace, window, cx| {
                                close_usage_popup(workspace, window, cx);
                            })
                            .log_err();
                        show_no_usages(editor, tooltip_anchor, cx);
                        return;
                    }
                    if !reference_errors.is_empty() {
                        let error = combine_reference_errors(
                            "Some language servers failed to return references",
                            reference_errors,
                        );
                        workspace
                            .update(cx, |workspace, cx| workspace.show_error(error, cx))
                            .log_err();
                    }

                    let definitions = project
                        .update(cx, |project, cx| project.definitions(&buffer, head, cx))
                        .await;
                    let definitions = match definitions {
                        Ok(definitions) => definitions.unwrap_or_default(),
                        Err(error) => {
                            log::error!("Failed to query definitions for usages: {error:#}");
                            Vec::new()
                        }
                    };
                    if !is_latest(cx) {
                        return;
                    }

                    let Ok(files) = cx
                        .update(|_, cx| build_usage_files(&reference_locations, &definitions, cx))
                    else {
                        return;
                    };
                    let total_usages: usize = files.iter().map(|file| file.usages.len()).sum();
                    if total_usages == 0 {
                        workspace
                            .update_in(cx, |workspace, window, cx| {
                                close_usage_popup(workspace, window, cx);
                            })
                            .log_err();
                        show_no_usages(editor, tooltip_anchor, cx);
                        return;
                    }
                    if total_usages == 1 {
                        if let Some(location) = files
                            .iter()
                            .flat_map(|file| file.usages.iter())
                            .next()
                            .map(|usage| Location {
                                buffer: usage.buffer.clone(),
                                range: usage.anchor_range.clone(),
                            })
                        {
                            workspace
                                .update_in(cx, |workspace, window, cx| {
                                    close_usage_popup(workspace, window, cx);
                                })
                                .log_err();
                            editor
                                .update_in(cx, |editor, window, cx| {
                                    editor
                                        .open_location(location, false, window, cx)
                                        .detach_and_log_err(cx);
                                })
                                .log_err();
                        }
                        return;
                    }

                    if show_in_multibuffer {
                        workspace
                            .update_in(cx, |workspace, window, cx| {
                                close_usage_popup(workspace, window, cx);
                            })
                            .log_err();
                        editor
                            .update_in(cx, |editor, window, cx| {
                                if let Some(task) = editor.find_all_references(
                                    &FindAllReferences::default(),
                                    window,
                                    cx,
                                ) {
                                    task.detach_and_log_err(cx);
                                }
                            })
                            .log_err();
                        return;
                    }

                    let semantic_tokens = cx.update(|_, cx| {
                        project.read(cx).lsp_store().update(cx, |lsp_store, cx| {
                            lsp_store.semantic_tokens(buffer.clone(), cx)
                        })
                    });
                    let semantic_tokens = match semantic_tokens {
                        Ok(task) => match task.await {
                            Ok(tokens) => Some(tokens),
                            Err(error) => {
                                log::error!(
                                    "Failed to query semantic tokens for usages: {error:#}"
                                );
                                None
                            }
                        },
                        Err(error) => {
                            log::error!(
                                "Failed to start semantic tokens query for usages: {error:#}"
                            );
                            None
                        }
                    };
                    if !is_latest(cx) {
                        return;
                    }
                    let symbol_from_tokens = if let Some(tokens) = semantic_tokens.as_ref() {
                        cx.update(|_, cx| {
                            resolve_symbol_info_from_tokens(&project, &buffer, head, tokens, cx)
                        })
                        .map_err(|error| {
                            log::error!(
                                "Failed to start resolving symbol info from tokens: {error:#}"
                            );
                        })
                        .ok()
                        .flatten()
                    } else {
                        None
                    };
                    let symbol = if let Some(symbol) = symbol_from_tokens {
                        symbol
                    } else {
                        let document_symbols = project
                            .update(cx, |project, cx| project.document_symbols(&buffer, cx))
                            .await;
                        let document_symbols = match document_symbols {
                            Ok(symbols) => Some(symbols),
                            Err(error) => {
                                log::error!(
                                    "Failed to query document symbols for usages: {error:#}"
                                );
                                None
                            }
                        };
                        if !is_latest(cx) {
                            return;
                        }
                        let Ok(symbol) = cx.update(|_, cx| {
                            document_symbols
                                .as_deref()
                                .and_then(|symbols| {
                                    resolve_symbol_info_from_document_symbols(
                                        &buffer, head, symbols, cx,
                                    )
                                })
                                .unwrap_or_else(|| fallback_symbol_info(&buffer, head, cx))
                        }) else {
                            return;
                        };
                        symbol
                    };

                    if !is_latest(cx) {
                        return;
                    }
                    let data = UsageData {
                        title: usage_title(&symbol),
                        files,
                    };
                    workspace
                        .update_in(cx, |workspace, window, cx| {
                            close_usage_popup(workspace, window, cx);
                            workspace.toggle_modal(window, cx, move |window, cx| {
                                UsagePopup::new(project, editor, data, window, cx)
                            });
                        })
                        .log_err();
                }
                .await;
                let finished_task = cx
                    .update(|_, cx| {
                        cx.default_global::<UsageQueryState>()
                            .finish_query(editor_id, generation)
                    })
                    .log_err()
                    .flatten();
                drop(finished_task);
            })
        })
        .log_err();
    if let Some(task) = task {
        cx.default_global::<UsageQueryState>()
            .attach_task(editor_id, generation, task);
    }
    true
}

fn show_no_usages(editor: WeakEntity<Editor>, anchor: Anchor, cx: &mut AsyncWindowContext) {
    editor
        .update_in(cx, |editor, window, cx| {
            editor.show_usage_tooltip(anchor, i18n::tr!("No usages"), window, cx);
        })
        .ok();
}

fn resolve_symbol_info_from_tokens(
    project: &Entity<Project>,
    buffer: &Entity<Buffer>,
    head: BufferAnchor,
    tokens: &BufferSemanticTokens,
    cx: &mut App,
) -> Option<UsageSymbolInfo> {
    let buffer = buffer.read(cx);
    let snapshot = buffer.snapshot();
    let head_offset: usize = snapshot.summary_for_anchor(&head);
    let tokens_by_server = tokens.tokens.as_ref()?;
    let language_name = buffer.language().map(|language| language.name());
    for (server_id, server_tokens) in tokens_by_server {
        for token in server_tokens.iter() {
            let start: usize = snapshot.summary_for_anchor(&token.range.start);
            let end: usize = snapshot.summary_for_anchor(&token.range.end);
            if start <= head_offset && head_offset < end {
                let type_name = project.read(cx).lsp_store().update(cx, |lsp_store, cx| {
                    lsp_store
                        .get_or_create_token_stylizer(*server_id, language_name.as_ref(), cx)
                        .and_then(|stylizer| stylizer.token_type_name(token.token_type).cloned())
                });
                if let Some(type_name) = type_name
                    && let Some(kind) = UsageSymbolType::from_semantic_token(type_name.as_ref())
                {
                    let name = snapshot.text_for_range(start..end).collect::<String>();
                    return Some(UsageSymbolInfo {
                        name: name.into(),
                        kind,
                    });
                }
            }
        }
    }
    None
}

fn resolve_symbol_info_from_document_symbols(
    buffer: &Entity<Buffer>,
    head: BufferAnchor,
    document_symbols: &[DocumentSymbol],
    cx: &App,
) -> Option<UsageSymbolInfo> {
    let snapshot = buffer.read(cx).snapshot();
    let head_offset: usize = snapshot.summary_for_anchor(&head);
    let symbol = find_document_symbol_at(document_symbols, &snapshot, head_offset)?;
    Some(UsageSymbolInfo {
        name: symbol.name.clone().into(),
        kind: UsageSymbolType::from_symbol_kind(symbol.kind),
    })
}

fn fallback_symbol_info(buffer: &Entity<Buffer>, head: BufferAnchor, cx: &App) -> UsageSymbolInfo {
    let snapshot = buffer.read(cx).snapshot();
    let (word_range, _) = snapshot.surrounding_word(head, None);
    let name = snapshot.text_for_range(word_range).collect::<String>();
    UsageSymbolInfo {
        name: name.into(),
        kind: UsageSymbolType::Symbol,
    }
}

fn find_document_symbol_at<'a>(
    symbols: &'a [DocumentSymbol],
    snapshot: &BufferSnapshot,
    head_offset: usize,
) -> Option<&'a DocumentSymbol> {
    for symbol in symbols {
        let symbol_start = snapshot.unclipped_point_utf16_to_offset(symbol.range.start);
        let symbol_end = snapshot.unclipped_point_utf16_to_offset(symbol.range.end);
        if symbol_start > head_offset || head_offset >= symbol_end {
            continue;
        }
        if let Some(found) = find_document_symbol_at(&symbol.children, snapshot, head_offset) {
            return Some(found);
        }
        let selection_start =
            snapshot.unclipped_point_utf16_to_offset(symbol.selection_range.start);
        let selection_end = snapshot.unclipped_point_utf16_to_offset(symbol.selection_range.end);
        if selection_start <= head_offset && head_offset < selection_end {
            return Some(symbol);
        }
    }
    None
}

fn usage_title(symbol: &UsageSymbolInfo) -> SharedString {
    format!(
        "{} {} {}",
        symbol.kind.label(),
        symbol.name,
        i18n::tr!("Usages")
    )
    .into()
}

fn build_usage_files(
    references: &[Location],
    definitions: &[LocationLink],
    cx: &App,
) -> Vec<UsageFile> {
    let mut declaration_ranges: HashMap<gpui::EntityId, Vec<Range<usize>>> = HashMap::default();
    for definition in definitions {
        let snapshot = definition.target.buffer.read(cx).snapshot();
        let start: usize = snapshot.summary_for_anchor(&definition.target.range.start);
        let end: usize = snapshot.summary_for_anchor(&definition.target.range.end);
        declaration_ranges
            .entry(definition.target.buffer.entity_id())
            .or_default()
            .push(start.min(end)..start.max(end));
    }

    let mut seen = HashSet::default();
    let mut files: Vec<UsageFile> = Vec::new();
    for location in references {
        let snapshot = location.buffer.read(cx).snapshot();
        let start: usize = snapshot.summary_for_anchor(&location.range.start);
        let end: usize = snapshot.summary_for_anchor(&location.range.end);
        let (start, end) = if start <= end {
            (start, end)
        } else {
            (end, start)
        };
        if let Some(ranges) = declaration_ranges.get(&location.buffer.entity_id())
            && ranges
                .iter()
                .any(|range| range.start <= start && end <= range.end)
        {
            continue;
        }
        if !seen.insert((location.buffer.entity_id(), start, end)) {
            continue;
        }
        let Some(file) = snapshot.file() else {
            continue;
        };
        let path = ProjectPath {
            worktree_id: file.worktree_id(cx),
            path: file.path().clone(),
        };
        let usage = UsageLocation {
            buffer: location.buffer.clone(),
            anchor_range: location.range.clone(),
            offset_range: start..end,
        };
        if let Some(index) = files.iter().position(|file| file.path == path) {
            files[index].usages.push(usage);
        } else {
            files.push(UsageFile {
                path,
                buffer: location.buffer.clone(),
                usages: vec![usage],
            });
        }
    }

    for file in &mut files {
        file.usages
            .sort_by_key(|usage| (usage.offset_range.start, usage.offset_range.end));
    }
    files.sort_by(|left, right| left.path.cmp(&right.path));
    files
}

struct UsagePopupState {
    files: Vec<UsageFile>,
    selected_file: Option<usize>,
    current_usage: usize,
}

pub(crate) struct UsagePopup {
    picker: Entity<Picker<UsagePopupDelegate>>,
    state: Rc<RefCell<UsagePopupState>>,
    _subscription: Subscription,
}

impl UsagePopup {
    fn new(
        project: Entity<Project>,
        editor: WeakEntity<Editor>,
        data: UsageData,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let state = Rc::new(RefCell::new(UsagePopupState {
            selected_file: (!data.files.is_empty()).then_some(0),
            files: data.files,
            current_usage: 0,
        }));
        // PreviewBackend is shared through Arc by the Picker API and only ever
        // used on the UI thread.
        #[allow(clippy::arc_with_non_send_sync)]
        let preview = Arc::new(UsagePreviewBackend::new(state.clone(), window, cx));
        let delegate = UsagePopupDelegate::new(project, editor, data.title, state.clone());
        let picker = cx.new(|cx| Picker::list_with_preview(delegate, preview, window, cx));
        picker.update(cx, |picker, cx| picker.show_preview_right(window, cx));
        let subscription = cx.subscribe(&picker, |_, _, _: &DismissEvent, cx| {
            cx.emit(DismissEvent);
        });
        Self {
            picker,
            state,
            _subscription: subscription,
        }
    }

    fn step_usage(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        {
            let mut state = self.state.borrow_mut();
            let Some(file_index) = state.selected_file else {
                return;
            };
            let Some(file) = state.files.get(file_index) else {
                return;
            };
            let count = file.usages.len();
            if count <= 1 {
                return;
            }
            let next = (state.current_usage as isize + delta).clamp(0, count as isize - 1) as usize;
            if next == state.current_usage {
                return;
            }
            state.current_usage = next;
        }
        self.picker
            .update(cx, |picker, cx| picker.refresh_preview(window, cx));
        cx.notify();
    }

    fn previous_usage(&mut self, _: &PreviousUsage, window: &mut Window, cx: &mut Context<Self>) {
        self.step_usage(-1, window, cx);
    }

    fn next_usage(&mut self, _: &NextUsage, window: &mut Window, cx: &mut Context<Self>) {
        self.step_usage(1, window, cx);
    }
}

impl ModalView for UsagePopup {}

impl EventEmitter<DismissEvent> for UsagePopup {}

impl Focusable for UsagePopup {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.picker.read(cx).focus_handle(cx)
    }
}

impl Render for UsagePopup {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .on_action(cx.listener(Self::previous_usage))
            .on_action(cx.listener(Self::next_usage))
            .child(self.picker.clone())
    }
}

struct UsagePopupDelegate {
    project: Entity<Project>,
    editor: WeakEntity<Editor>,
    title: SharedString,
    state: Rc<RefCell<UsagePopupState>>,
    candidates: Arc<[StringMatchCandidate]>,
    matches: Vec<usize>,
    selected_index: usize,
}

impl UsagePopupDelegate {
    fn new(
        project: Entity<Project>,
        editor: WeakEntity<Editor>,
        title: SharedString,
        state: Rc<RefCell<UsagePopupState>>,
    ) -> Self {
        let candidates = state
            .borrow()
            .files
            .iter()
            .enumerate()
            .map(|(index, file)| {
                StringMatchCandidate::new(
                    index,
                    &format!(
                        "{} {}",
                        file.path.path.file_name().unwrap_or_default(),
                        file.path.path.as_unix_str()
                    ),
                )
            })
            .collect();
        let matches = (0..state.borrow().files.len()).collect();
        Self {
            project,
            editor,
            title,
            state,
            candidates,
            matches,
            selected_index: 0,
        }
    }

    fn selected_usage(&self) -> Option<UsageLocation> {
        let state = self.state.borrow();
        let file = state.files.get(state.selected_file?)?;
        file.usages.get(state.current_usage).cloned()
    }
}

impl PickerDelegate for UsagePopupDelegate {
    type ListItem = ListItem;

    fn name() -> &'static str {
        "usage popup"
    }

    fn match_count(&self) -> usize {
        self.matches.len()
    }

    fn selected_index(&self) -> usize {
        self.selected_index
    }

    fn set_selected_index(
        &mut self,
        index: usize,
        _window: &mut Window,
        cx: &mut Context<Picker<Self>>,
    ) {
        self.selected_index = index;
        let file_index = self.matches.get(index).copied();
        let mut state = self.state.borrow_mut();
        // Re-selecting the current file (clicking the row again, or wrapping
        // around a single-file list) must not move the preview away from the
        // usage the user already navigated to.
        if state.selected_file != file_index {
            state.selected_file = file_index;
            state.current_usage = 0;
        }
        cx.notify();
    }

    fn wraps_selection(&self) -> bool {
        false
    }

    fn select_on_hover(&self) -> bool {
        false
    }

    fn dismiss_on_blur(&self) -> bool {
        false
    }

    fn can_select(
        &self,
        index: usize,
        _window: &mut Window,
        _cx: &mut Context<Picker<Self>>,
    ) -> bool {
        index < self.matches.len()
    }

    fn placeholder_text(&self, _window: &mut Window, _cx: &mut App) -> Arc<str> {
        Arc::from(i18n::tr!("Filter files…").to_string())
    }

    fn no_matches_text(&self, _window: &mut Window, _cx: &mut App) -> Option<SharedString> {
        Some(i18n::tr!("No matching files"))
    }

    fn update_matches(
        &mut self,
        query: String,
        _window: &mut Window,
        cx: &mut Context<Picker<Self>>,
    ) -> Task<()> {
        let query = query.trim().to_owned();
        let candidates = self.candidates.clone();
        cx.spawn(async move |picker, cx| {
            let matches = if query.is_empty() {
                (0..candidates.len()).collect()
            } else {
                let string_matches = fuzzy::match_strings(
                    &candidates,
                    &query,
                    false,
                    true,
                    candidates.len(),
                    &Default::default(),
                    cx.background_executor().clone(),
                )
                .await;
                let mut indices = string_matches
                    .into_iter()
                    .map(|string_match| string_match.candidate_id)
                    .collect::<Vec<_>>();
                indices.sort_unstable();
                indices
            };
            picker
                .update(cx, |picker, cx| {
                    picker.delegate.matches = matches;
                    picker.delegate.selected_index = 0;
                    let mut state = picker.delegate.state.borrow_mut();
                    state.selected_file = picker.delegate.matches.first().copied();
                    state.current_usage = 0;
                    cx.notify();
                })
                .ok();
        })
    }

    fn confirm(&mut self, _secondary: bool, window: &mut Window, cx: &mut Context<Picker<Self>>) {
        let Some(usage) = self.selected_usage() else {
            cx.emit(DismissEvent);
            return;
        };
        let Some(editor) = self.editor.upgrade() else {
            cx.emit(DismissEvent);
            return;
        };
        let location = Location {
            buffer: usage.buffer,
            range: usage.anchor_range,
        };
        editor.update(cx, |editor, cx| {
            editor
                .open_location(location, false, window, cx)
                .detach_and_log_err(cx);
        });
        cx.emit(DismissEvent);
    }

    fn dismissed(&mut self, _window: &mut Window, cx: &mut Context<Picker<Self>>) {
        cx.emit(DismissEvent);
    }

    fn try_get_preview_data_for_match(&self, _cx: &App) -> Option<PreviewUpdate> {
        let state = self.state.borrow();
        let file = state.files.get(state.selected_file?)?;
        let usage = file.usages.get(state.current_usage)?;
        Some(PreviewUpdate::from_buffer(
            file.buffer.clone(),
            MatchLocation {
                anchor_range: usage.anchor_range.clone(),
                range: usage.offset_range.clone(),
            },
        ))
    }

    fn render_editor(
        &self,
        editor: &Arc<dyn ErasedEditor>,
        window: &mut Window,
        cx: &mut Context<Picker<Self>>,
    ) -> Option<Div> {
        Some(
            v_flex()
                .child(
                    h_flex().px_2p5().pt_2().pb_1().child(
                        Label::new(self.title.clone())
                            .size(LabelSize::Large)
                            .truncate(),
                    ),
                )
                .child(Divider::horizontal())
                .child(
                    h_flex()
                        .h_9()
                        .px_2p5()
                        .flex_none()
                        .overflow_hidden()
                        .child(div().flex_1().child(editor.render(window, cx))),
                ),
        )
    }

    fn render_match(
        &self,
        index: usize,
        selected: bool,
        _window: &mut Window,
        cx: &mut Context<Picker<Self>>,
    ) -> Option<Self::ListItem> {
        let file_index = *self.matches.get(index)?;
        let state = self.state.borrow();
        let file = state.files.get(file_index)?;
        let path_style = self.project.read(cx).path_style(cx);
        let file_name = file
            .path
            .path
            .file_name()
            .map(|name| name.to_string())
            .unwrap_or_default();
        let directory = file
            .path
            .path
            .parent()
            .map(|parent| parent.display(path_style))
            .unwrap_or_default();
        let file_icon = ItemSettings::get_global(cx)
            .file_icons
            .then(|| file_icons::FileIcons::get_icon(file.path.path.as_std_path(), cx))
            .flatten()
            .map(|icon| {
                Icon::from_path(icon)
                    .color(Color::Muted)
                    .size(IconSize::Small)
            });

        let picker = cx.entity();
        Some(
            ListItem::new(index)
                .inset(true)
                .spacing(ListItemSpacing::Sparse)
                .toggle_state(selected)
                .child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .gap_1p5()
                        .children(file_icon)
                        .child(
                            h_flex()
                                .min_w_0()
                                .gap_1()
                                .child(Label::new(file_name).size(LabelSize::Small))
                                .when(!directory.is_empty(), |this| {
                                    this.child(
                                        Label::new(directory)
                                            .size(LabelSize::Small)
                                            .color(Color::Muted)
                                            .truncate_start(),
                                    )
                                }),
                        ),
                )
                .on_click(move |event: &ClickEvent, window, cx| {
                    cx.stop_propagation();
                    window.prevent_default();
                    picker.update(cx, |picker, cx| {
                        picker.set_selected_index(index, None, true, window, cx);
                        if event.click_count() == 2 {
                            picker.confirm_selected(window, cx);
                        }
                    });
                }),
        )
    }
}

struct UsageCurrentRow;

struct UsagePreviewBackend {
    state: Rc<RefCell<UsagePopupState>>,
    preview_editor: Entity<Editor>,
    current_range: RefCell<Option<Range<Anchor>>>,
    message: RefCell<Option<SharedString>>,
}

impl UsagePreviewBackend {
    fn new(state: Rc<RefCell<UsagePopupState>>, window: &mut Window, cx: &mut App) -> Self {
        let multi_buffer = cx.new(|_| MultiBuffer::without_headers(Capability::ReadWrite));
        let preview_editor = cx.new(|cx| {
            let mut editor = Editor::for_multibuffer(multi_buffer, None, window, cx);
            let settings = EditorSettings::get_global(cx).clone();
            editor.set_read_only(true);
            editor.set_input_enabled(false);
            editor.disable_diagnostics(cx);
            editor.disable_inline_diagnostics();
            editor.disable_expand_excerpt_buttons(cx);
            editor.disable_mouse_wheel_zoom();
            editor.disable_scrollbars_and_minimap(window, cx);
            editor.set_show_gutter(settings.gutter.line_numbers, cx);
            editor.set_show_line_numbers(settings.gutter.line_numbers, cx);
            editor.set_show_breakpoints(false, cx);
            editor.set_show_bookmarks(false, cx);
            editor.set_show_code_actions(false, cx);
            editor.set_show_runnables(false, cx);
            editor.set_show_git_diff_gutter(false, cx);
            editor.set_show_wrap_guides(false, cx);
            editor.set_show_indent_guides(false, cx);
            editor.set_show_cursor_when_unfocused(true, cx);
            editor.set_soft_wrap_mode(language::language_settings::SoftWrap::None, cx);
            editor
        });
        Self {
            state,
            preview_editor,
            current_range: RefCell::new(None),
            message: RefCell::new(Some(i18n::tr!("No matching files"))),
        }
    }

    fn update_preview(&self, buffer: Entity<Buffer>, window: &mut Window, cx: &mut App) {
        let (usages, current_index) = {
            let state = self.state.borrow();
            let Some(file_index) = state.selected_file else {
                return;
            };
            let Some(file) = state.files.get(file_index) else {
                return;
            };
            (file.usages.clone(), state.current_usage)
        };
        let snapshot = buffer.read(cx).snapshot();
        let max_point = snapshot.max_point();
        let multi_buffer = self.preview_editor.read(cx).buffer().clone();
        multi_buffer.update(cx, |multi_buffer, cx| {
            multi_buffer.clear(cx);
            multi_buffer.set_excerpts_for_buffer(
                buffer.clone(),
                [BufferPoint::new(0, 0)..max_point],
                0,
                cx,
            );
        });
        let (ranges, current_range, current_range_index) = {
            let multi_buffer_snapshot = multi_buffer.read(cx).snapshot(cx);
            let mut ranges = Vec::with_capacity(usages.len());
            let mut current_range = None;
            for (index, usage) in usages.iter().enumerate() {
                let Some(range) = multi_buffer_snapshot
                    .anchor_in_excerpt(usage.anchor_range.start)
                    .zip(multi_buffer_snapshot.anchor_in_excerpt(usage.anchor_range.end))
                    .map(|(start, end)| start..end)
                else {
                    continue;
                };
                if index == current_index {
                    current_range = Some(range.clone());
                }
                ranges.push((index, range));
            }
            let current_range_index = ranges.iter().position(|(index, _)| *index == current_index);
            (ranges, current_range, current_range_index)
        };
        let highlight_ranges = ranges
            .iter()
            .map(|(_, range)| range.clone())
            .collect::<Vec<_>>();
        self.current_range.replace(current_range.clone());
        self.preview_editor.update(cx, |editor, cx| {
            editor.clear_background_highlights(HighlightKey::PickerPreview, cx);
            editor.clear_row_highlights::<UsageCurrentRow>();
            editor.highlight_background(
                HighlightKey::PickerPreview,
                &highlight_ranges,
                move |index, theme| {
                    if Some(*index) == current_range_index {
                        theme.colors().editor_active_line_background
                    } else {
                        theme.colors().search_match_background
                    }
                },
                cx,
            );
            if let Some(range) = current_range.clone() {
                editor.highlight_rows::<UsageCurrentRow>(
                    range,
                    |cx| cx.theme().colors().editor_active_line_background,
                    RowHighlightOptions::default(),
                    cx,
                );
            }
        });
        self.message.replace(None);
        scroll_preview_to_current(&self.preview_editor, current_range.clone(), window, cx);
        let preview_editor = self.preview_editor.clone();
        window.defer(cx, move |window, cx| {
            scroll_preview_to_current(&preview_editor, current_range, window, cx);
        });
    }
}

impl PreviewBackend for UsagePreviewBackend {
    fn update(&self, update: PreviewUpdate, window: &mut Window, cx: &mut App) {
        let buffer = match update.source {
            PreviewSource::Buffer(buffer) => buffer,
            _ => {
                self.message.replace(Some(i18n::tr!("No matching files")));
                self.preview_editor.update(cx, |_, cx| cx.notify());
                return;
            }
        };
        self.update_preview(buffer, window, cx);
        self.preview_editor.update(cx, |_, cx| cx.notify());
    }

    fn render(&self, _layout: PreviewLayout, _cx: &mut App) -> AnyElement {
        if let Some(message) = self.message.borrow().as_ref() {
            return v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .child(Label::new(message.clone()).color(Color::Muted))
                .into_any_element();
        }

        let state = self.state.borrow();
        let (count, current) = state
            .selected_file
            .and_then(|index| state.files.get(index))
            .map(|file| (file.usages.len(), state.current_usage))
            .unwrap_or((0, 0));
        let previous_disabled = count <= 1 || current == 0;
        let next_disabled = count <= 1 || current + 1 >= count;
        let buttons = h_flex()
            .absolute()
            .top_1()
            .right_1()
            .gap_1()
            .child(
                IconButton::new("usage-popup-previous", IconName::ChevronUp)
                    .icon_size(IconSize::Small)
                    .disabled(previous_disabled)
                    .tooltip(Tooltip::text(i18n::tr!("Previous Usage")))
                    .on_click(move |_, window, cx| {
                        window.dispatch_action(PreviousUsage.boxed_clone(), cx);
                    }),
            )
            .child(
                IconButton::new("usage-popup-next", IconName::ChevronDown)
                    .icon_size(IconSize::Small)
                    .disabled(next_disabled)
                    .tooltip(Tooltip::text(i18n::tr!("Next Usage")))
                    .on_click(move |_, window, cx| {
                        window.dispatch_action(NextUsage.boxed_clone(), cx);
                    }),
            );
        let preview_overlay = div().absolute().inset_0().block_mouse_except_scroll();
        div()
            .relative()
            .size_full()
            .child(self.preview_editor.clone())
            .child(preview_overlay)
            .child(buttons)
            .into_any_element()
    }

    fn adjust_to_new_size(&self, window: &mut Window, cx: &mut App) {
        let current_range = self.current_range.borrow().clone();
        scroll_preview_to_current(&self.preview_editor, current_range, window, cx);
    }

    fn clear(&self, cx: &mut App) {
        self.message.replace(Some(i18n::tr!("No matching files")));
        self.current_range.replace(None);
        self.preview_editor.update(cx, |_, cx| cx.notify());
    }
}

fn scroll_preview_to_current(
    preview_editor: &Entity<Editor>,
    range: Option<Range<Anchor>>,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(range) = range else {
        return;
    };
    let (start, end, visible_line_count, visible_column_count) =
        preview_editor.update(cx, |editor, cx| {
            let display_snapshot = editor.display_snapshot(cx);
            (
                range.start.to_display_point(&display_snapshot),
                range.end.to_display_point(&display_snapshot),
                editor.visible_line_count(),
                editor.visible_column_count(),
            )
        });
    let row = start.row().as_f64();
    let y = visible_line_count.map_or(row, |visible| (row - (visible - 1.0) / 2.0).max(0.0));
    let centered_x = visible_column_count.map_or(0.0, |visible_columns| {
        let min_x_for_end = (end.column() as f64 - visible_columns + 1.0).max(0.0);
        min_x_for_end.min(start.column() as f64)
    });
    preview_editor.update(cx, |editor, cx| {
        editor.set_scroll_position(gpui::Point::new(centered_x, y), window, cx);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use editor::test::editor_lsp_test_context::EditorLspTestContext;
    use futures::StreamExt as _;
    use futures::channel::{mpsc, oneshot};
    use gpui::{TestAppContext, UpdateGlobal as _};
    use indoc::indoc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    const SOURCE: &str = indoc! {r#"
        fn main() {
            let aˇbc = 123;
            let xyz = abc;
            let total = abc + xyz;
        }
    "#};

    const ABC_REFERENCES: &[(u32, u32, u32)] = &[(1, 8, 11), (2, 14, 17), (3, 16, 19)];
    const XYZ_REFERENCES: &[(u32, u32, u32)] = &[(2, 8, 11), (3, 22, 25)];

    fn references(uri: lsp::Uri, ranges: &[(u32, u32, u32)]) -> Vec<lsp::Location> {
        ranges
            .iter()
            .map(|&(row, start, end)| lsp::Location {
                uri: uri.clone(),
                range: lsp::Range::new(
                    lsp::Position::new(row, start),
                    lsp::Position::new(row, end),
                ),
            })
            .collect()
    }

    fn references_capability() -> lsp::ServerCapabilities {
        lsp::ServerCapabilities {
            references_provider: Some(lsp::OneOf::Left(true)),
            ..Default::default()
        }
    }

    async fn usage_cx(
        capabilities: lsp::ServerCapabilities,
        cx: &mut TestAppContext,
    ) -> EditorLspTestContext {
        cx.update(crate::init);
        EditorLspTestContext::new_rust(capabilities, cx).await
    }

    fn trigger_find_all_references(cx: &mut EditorLspTestContext) {
        let editor = cx.editor.clone();
        cx.update(|window, cx| {
            assert!(
                find_usages(&editor.downgrade(), window, cx),
                "the editor should accept the usage query"
            );
        });
        cx.run_until_parked();
    }

    fn active_popup(cx: &mut EditorLspTestContext) -> Option<Entity<UsagePopup>> {
        let workspace = cx.workspace.clone();
        cx.update(|_window, cx| workspace.read(cx).active_modal::<UsagePopup>(cx))
    }

    fn notification_count(cx: &mut EditorLspTestContext) -> usize {
        cx.update_workspace(|workspace, _window, _cx| workspace.notification_views().len())
    }

    fn tooltip_text(cx: &mut EditorLspTestContext) -> Option<SharedString> {
        cx.editor(|editor, _, _| editor.usage_tooltip_text())
    }

    fn set_references_handler(cx: &EditorLspTestContext, ranges: &'static [(u32, u32, u32)]) {
        cx.lsp
            .set_request_handler::<lsp::request::References, _, _>(move |params, _| {
                let uri = params.text_document_position.text_document.uri;
                async move { Ok(Some(references(uri, ranges))) }
            });
    }

    fn press_next_usage_row(
        cx: &mut EditorLspTestContext,
        picker: &Entity<Picker<UsagePopupDelegate>>,
    ) {
        cx.update(|window, cx| {
            picker.update(cx, |picker, cx| picker.select_next_item(window, cx));
        });
        cx.run_until_parked();
    }

    fn press_previous_usage_row(
        cx: &mut EditorLspTestContext,
        picker: &Entity<Picker<UsagePopupDelegate>>,
    ) {
        cx.update(|window, cx| {
            picker.update(cx, |picker, cx| picker.select_previous_item(window, cx));
        });
        cx.run_until_parked();
    }

    fn make_buffer(cx: &mut EditorLspTestContext, text: &str) -> Entity<Buffer> {
        let text = text.to_owned();
        cx.update(|_, cx| cx.new(|cx| Buffer::local(text, cx)))
    }

    fn usage_at(buffer: &Entity<Buffer>, start: usize, end: usize, cx: &mut App) -> UsageLocation {
        let snapshot = buffer.read(cx).snapshot();
        UsageLocation {
            buffer: buffer.clone(),
            anchor_range: snapshot.anchor_after(start)..snapshot.anchor_before(end),
            offset_range: start..end,
        }
    }

    fn usage_file(path: &str, buffer: Entity<Buffer>, usages: Vec<UsageLocation>) -> UsageFile {
        UsageFile {
            path: ProjectPath {
                worktree_id: project::WorktreeId::from_proto(0),
                path: util::rel_path::RelPath::from_unix_str(path)
                    .expect("valid relative path")
                    .into(),
            },
            buffer,
            usages,
        }
    }

    fn open_synthetic_usage_popup(
        cx: &mut EditorLspTestContext,
        title: &str,
        files: Vec<UsageFile>,
    ) {
        let editor = cx.editor.clone();
        let project = cx.update(|_, cx| {
            editor
                .read(cx)
                .project()
                .expect("test editor should belong to a project")
                .clone()
        });
        let data = UsageData {
            title: title.into(),
            files,
        };
        let workspace = cx.workspace.clone();
        cx.update(|window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.toggle_modal(window, cx, |window, cx| {
                    UsagePopup::new(project, editor.downgrade(), data, window, cx)
                });
            });
        });
        cx.run_until_parked();
    }

    fn popup_summary(
        popup: &Entity<UsagePopup>,
        cx: &mut EditorLspTestContext,
    ) -> (SharedString, Vec<Vec<Range<usize>>>) {
        cx.update(|_, cx| {
            let popup = popup.read(cx);
            let title = popup.picker.read(cx).delegate.title.clone();
            let state = popup.state.borrow();
            let offsets = state
                .files
                .iter()
                .map(|file| {
                    file.usages
                        .iter()
                        .map(|usage| usage.offset_range.clone())
                        .collect()
                })
                .collect();
            (title, offsets)
        })
    }

    #[test]
    fn test_usage_query_state_reclaims_only_matching_completed_slots() {
        let mut state = UsageQueryState::default();
        let first_editor = EntityId::from(1u64);
        let second_editor = EntityId::from(2u64);
        state.latest.insert(first_editor, 5);
        state.tasks.insert(
            first_editor,
            UsageTaskSlot {
                generation: 5,
                task: Task::ready(()),
            },
        );
        state.latest.insert(second_editor, 7);
        state.tasks.insert(
            second_editor,
            UsageTaskSlot {
                generation: 7,
                task: Task::ready(()),
            },
        );

        // A stale task from an older generation must not remove the newer task slot.
        assert!(state.finish_query(first_editor, 4).is_none());
        assert_eq!(state.latest.get(&first_editor), Some(&5));
        assert_eq!(
            state.tasks.get(&first_editor).map(|slot| slot.generation),
            Some(5)
        );

        // A mismatched task token must not release the slot either.
        state.latest.insert(first_editor, 6);
        assert!(state.finish_query(first_editor, 6).is_none());
        assert_eq!(state.latest.get(&first_editor), Some(&6));
        assert_eq!(
            state.tasks.get(&first_editor).map(|slot| slot.generation),
            Some(5)
        );

        // Only the matching latest generation and task token release their own slot.
        state.latest.insert(first_editor, 5);
        let finished = state.finish_query(first_editor, 5);
        assert!(finished.is_some());
        drop(finished);
        assert!(!state.latest.contains_key(&first_editor));
        assert!(!state.tasks.contains_key(&first_editor));
        assert!(!state.editors.contains_key(&first_editor));

        // An older completion attempt must leave a newer task registered.
        state.latest.insert(first_editor, 9);
        state.tasks.insert(
            first_editor,
            UsageTaskSlot {
                generation: 9,
                task: Task::ready(()),
            },
        );
        assert!(state.finish_query(first_editor, 5).is_none());
        assert_eq!(state.latest.get(&first_editor), Some(&9));
        assert_eq!(
            state.tasks.get(&first_editor).map(|slot| slot.generation),
            Some(9)
        );
        let finished = state.finish_query(first_editor, 9);
        assert!(finished.is_some());
        drop(finished);
        assert!(!state.latest.contains_key(&first_editor));
        assert!(!state.tasks.contains_key(&first_editor));
        assert_eq!(state.latest.get(&second_editor), Some(&7));
        assert!(state.tasks.contains_key(&second_editor));
    }

    #[test]
    fn test_usage_query_state_retires_released_editor_slots() {
        let mut state = UsageQueryState::default();
        let released_editor = EntityId::from(11u64);
        let live_editor = EntityId::from(12u64);
        for (editor_id, generation) in [(released_editor, 1), (live_editor, 2)] {
            state.latest.insert(editor_id, generation);
            state.tasks.insert(
                editor_id,
                UsageTaskSlot {
                    generation,
                    task: Task::ready(()),
                },
            );
        }

        let retired = state.retire_editors([released_editor]);
        assert_eq!(retired.len(), 1);
        drop(retired);
        assert!(!state.latest.contains_key(&released_editor));
        assert!(!state.tasks.contains_key(&released_editor));
        assert_eq!(state.latest.get(&live_editor), Some(&2));
        assert_eq!(
            state.tasks.get(&live_editor).map(|slot| slot.generation),
            Some(2)
        );

        // A late completion from the released generation cannot remove a newer slot
        // registered under the same key.
        state.latest.insert(released_editor, 3);
        state.tasks.insert(
            released_editor,
            UsageTaskSlot {
                generation: 3,
                task: Task::ready(()),
            },
        );
        assert!(state.finish_query(released_editor, 1).is_none());
        assert_eq!(state.latest.get(&released_editor), Some(&3));
        assert_eq!(
            state
                .tasks
                .get(&released_editor)
                .map(|slot| slot.generation),
            Some(3)
        );
    }

    fn query_registry_sizes(cx: &mut EditorLspTestContext) -> (usize, usize, usize) {
        cx.update(|_, cx| {
            let state = cx.default_global::<UsageQueryState>();
            (state.latest.len(), state.tasks.len(), state.editors.len())
        })
    }

    #[gpui::test]
    async fn test_completed_usage_queries_release_query_registry_slots(cx: &mut TestAppContext) {
        let mut cx = usage_cx(references_capability(), cx).await;
        cx.set_state(SOURCE);
        set_references_handler(&cx, ABC_REFERENCES);
        assert_eq!(query_registry_sizes(&mut cx), (0, 0, 0));

        trigger_find_all_references(&mut cx);
        assert!(active_popup(&mut cx).is_some());
        assert_eq!(
            query_registry_sizes(&mut cx),
            (0, 0, 0),
            "a completed query should release its registry slot"
        );

        cx.lsp
            .set_request_handler::<lsp::request::References, _, _>(async move |_params, _| {
                Err::<Option<Vec<lsp::Location>>, anyhow::Error>(anyhow::anyhow!(
                    "test references failure"
                ))
            });
        trigger_find_all_references(&mut cx);
        assert!(active_popup(&mut cx).is_none());
        assert_eq!(
            query_registry_sizes(&mut cx),
            (0, 0, 0),
            "a failed query should release its registry slot"
        );
    }

    #[gpui::test]
    async fn test_usage_popup_selection_stops_at_file_boundaries(cx: &mut TestAppContext) {
        let mut cx = usage_cx(references_capability(), cx).await;
        let buffer_a = make_buffer(&mut cx, "alpha value\n");
        let buffer_b = make_buffer(&mut cx, "beta value\nbeta other\n");
        let files = cx.update(|_, cx| {
            let usage_a = usage_at(&buffer_a, 0, 5, cx);
            let usage_b_first = usage_at(&buffer_b, 0, 4, cx);
            let usage_b_second = usage_at(&buffer_b, 11, 15, cx);
            vec![
                usage_file("A.java", buffer_a.clone(), vec![usage_a]),
                usage_file(
                    "B.java",
                    buffer_b.clone(),
                    vec![usage_b_first, usage_b_second],
                ),
            ]
        });
        open_synthetic_usage_popup(&mut cx, "Symbol sample Usages", files);
        let popup = active_popup(&mut cx).expect("usage popup should be open");
        let picker = cx.update(|_, cx| popup.read(cx).picker.clone());
        let selection = |cx: &mut EditorLspTestContext| {
            cx.update(|_, cx| {
                let popup = popup.read(cx);
                let state = popup.state.borrow();
                (
                    popup.picker.read(cx).delegate.selected_index(),
                    state.selected_file,
                    state.current_usage,
                )
            })
        };
        assert_eq!(selection(&mut cx), (0, Some(0), 0));

        press_previous_usage_row(&mut cx, &picker);
        assert_eq!(
            selection(&mut cx),
            (0, Some(0), 0),
            "up on the first file should stay on the first file"
        );
        press_next_usage_row(&mut cx, &picker);
        assert_eq!(selection(&mut cx), (1, Some(1), 0));
        press_next_usage_row(&mut cx, &picker);
        assert_eq!(
            selection(&mut cx),
            (1, Some(1), 0),
            "down on the last file should stay on the last file"
        );
        press_previous_usage_row(&mut cx, &picker);
        assert_eq!(selection(&mut cx), (0, Some(0), 0));
    }

    #[gpui::test]
    async fn test_reselecting_current_file_preserves_selected_usage(cx: &mut TestAppContext) {
        let plain_source = SOURCE.replace('ˇ', "");
        let mut cx = usage_cx(references_capability(), cx).await;
        cx.set_state(SOURCE);
        set_references_handler(&cx, ABC_REFERENCES);
        trigger_find_all_references(&mut cx);

        let popup = active_popup(&mut cx).expect("multiple usages should open the popup");
        let picker = cx.update(|_, cx| popup.read(cx).picker.clone());
        let current_usage = |cx: &mut EditorLspTestContext| {
            cx.update(|_, cx| popup.read(cx).state.borrow().current_usage)
        };
        assert_eq!(current_usage(&mut cx), 0);
        assert_eq!(
            popup_summary(&popup, &mut cx).1,
            vec![
                plain_source
                    .match_indices("abc")
                    .map(|(start, _)| start..start + 3)
                    .collect::<Vec<_>>()
            ]
        );

        cx.update(|window, cx| {
            window.dispatch_action(NextUsage.boxed_clone(), cx);
        });
        cx.run_until_parked();
        assert_eq!(
            current_usage(&mut cx),
            1,
            "NextUsage should move to the second usage of the file"
        );

        // A single-file list must not reset the current usage when arrows are pressed.
        press_previous_usage_row(&mut cx, &picker);
        assert_eq!(current_usage(&mut cx), 1);
        press_next_usage_row(&mut cx, &picker);
        assert_eq!(current_usage(&mut cx), 1);

        // Clicking an already selected row and confirming is what a double-click does.
        cx.update(|window, cx| {
            picker.update(cx, |picker, cx| {
                picker.set_selected_index(0, None, true, window, cx);
            });
        });
        assert_eq!(
            current_usage(&mut cx),
            1,
            "re-selecting the same file must preserve the current usage"
        );
        let second_start = plain_source
            .match_indices("abc")
            .nth(1)
            .expect("second usage")
            .0;
        let selected_offset = cx.update(|_, cx| {
            popup
                .read(cx)
                .picker
                .read(cx)
                .delegate
                .selected_usage()
                .expect("selected usage")
                .offset_range
        });
        assert_eq!(selected_offset, second_start..second_start + 3);

        cx.update(|window, cx| {
            picker.update(cx, |picker, cx| picker.confirm_selected(window, cx));
        });
        cx.run_until_parked();
        assert!(
            active_popup(&mut cx).is_none(),
            "confirm should close the popup"
        );
        cx.assert_editor_state(indoc! {r#"
            fn main() {
                let abc = 123;
                let xyz = «abcˇ»;
                let total = abc + xyz;
            }
        "#});
    }

    #[gpui::test]
    async fn test_find_all_references_replaces_open_popup_with_new_results(
        cx: &mut TestAppContext,
    ) {
        let plain_source = SOURCE.replace('ˇ', "");
        let on_xyz = plain_source.replace("let xyz = abc;", "let «xyzˇ» = abc;");
        let mut cx = usage_cx(references_capability(), cx).await;
        cx.set_state(SOURCE);
        let request_index = Arc::new(AtomicUsize::new(0));
        let next_request_index = request_index.clone();
        cx.lsp
            .set_request_handler::<lsp::request::References, _, _>(move |params, _| {
                let index = next_request_index.fetch_add(1, Ordering::SeqCst);
                let uri = params.text_document_position.text_document.uri;
                async move {
                    let ranges = if index == 0 {
                        ABC_REFERENCES
                    } else {
                        XYZ_REFERENCES
                    };
                    Ok(Some(references(uri, ranges)))
                }
            });

        trigger_find_all_references(&mut cx);
        let old_popup = active_popup(&mut cx).expect("first query should open the popup");
        let (old_title, old_offsets) = popup_summary(&old_popup, &mut cx);
        assert_eq!(old_title.as_ref(), "Symbol abc Usages");
        assert_eq!(
            old_offsets,
            vec![
                plain_source
                    .match_indices("abc")
                    .map(|(start, _)| start..start + 3)
                    .collect::<Vec<_>>()
            ]
        );

        cx.set_selections_state(&on_xyz);
        trigger_find_all_references(&mut cx);
        let new_popup = active_popup(&mut cx).expect("the second query should leave a popup open");
        assert_ne!(new_popup.entity_id(), old_popup.entity_id());
        let (new_title, new_offsets) = popup_summary(&new_popup, &mut cx);
        assert_eq!(new_title.as_ref(), "Symbol xyz Usages");
        assert_eq!(
            new_offsets,
            vec![
                plain_source
                    .match_indices("xyz")
                    .map(|(start, _)| start..start + 3)
                    .collect::<Vec<_>>()
            ]
        );
    }

    #[gpui::test]
    async fn test_single_zero_and_error_results_close_open_popup(cx: &mut TestAppContext) {
        let mut cx = usage_cx(references_capability(), cx).await;
        cx.set_state(SOURCE);

        set_references_handler(&cx, ABC_REFERENCES);
        trigger_find_all_references(&mut cx);
        assert!(active_popup(&mut cx).is_some());
        set_references_handler(&cx, &[(2, 14, 17)]);
        trigger_find_all_references(&mut cx);
        assert!(
            active_popup(&mut cx).is_none(),
            "a single usage should close the previous popup before navigating"
        );
        cx.assert_editor_state(indoc! {r#"
            fn main() {
                let abc = 123;
                let xyz = «abcˇ»;
                let total = abc + xyz;
            }
        "#});

        cx.set_selections_state(SOURCE);
        set_references_handler(&cx, ABC_REFERENCES);
        trigger_find_all_references(&mut cx);
        assert!(active_popup(&mut cx).is_some());
        set_references_handler(&cx, &[]);
        trigger_find_all_references(&mut cx);
        assert!(
            active_popup(&mut cx).is_none(),
            "zero usages should close the previous popup"
        );
        assert_eq!(tooltip_text(&mut cx).as_deref(), Some("No usages"));
        assert_eq!(notification_count(&mut cx), 0);

        cx.set_selections_state(SOURCE);
        set_references_handler(&cx, ABC_REFERENCES);
        trigger_find_all_references(&mut cx);
        assert!(active_popup(&mut cx).is_some());
        cx.lsp
            .set_request_handler::<lsp::request::References, _, _>(async move |_params, _| {
                Err::<Option<Vec<lsp::Location>>, anyhow::Error>(anyhow::anyhow!(
                    "test references failure"
                ))
            });
        trigger_find_all_references(&mut cx);
        assert!(
            active_popup(&mut cx).is_none(),
            "a failed query should close the previous popup"
        );
        assert_eq!(tooltip_text(&mut cx), None);
        assert_eq!(notification_count(&mut cx), 1);
    }

    #[gpui::test]
    async fn test_references_error_is_reported_instead_of_no_usages(cx: &mut TestAppContext) {
        let mut cx = usage_cx(references_capability(), cx).await;
        cx.set_state(SOURCE);
        cx.lsp
            .set_request_handler::<lsp::request::References, _, _>(async move |_params, _| {
                Err::<Option<Vec<lsp::Location>>, anyhow::Error>(anyhow::anyhow!(
                    "test references failure"
                ))
            });

        trigger_find_all_references(&mut cx);

        assert!(
            active_popup(&mut cx).is_none(),
            "errors must not open a popup"
        );
        assert_eq!(
            tooltip_text(&mut cx),
            None,
            "an error must not be reported as No usages"
        );
        assert_eq!(
            notification_count(&mut cx),
            1,
            "the language server error should surface as a workspace error"
        );
    }

    #[gpui::test]
    async fn test_slow_references_do_not_override_newer_query(cx: &mut TestAppContext) {
        let plain_source = SOURCE.replace('ˇ', "");
        let on_xyz = plain_source.replace("let xyz = abc;", "let «xyzˇ» = abc;");
        let mut cx = usage_cx(references_capability(), cx).await;
        cx.set_state(SOURCE);

        type ReferencesResult = anyhow::Result<Option<Vec<lsp::Location>>>;
        let (response_senders, mut response_receivers) =
            mpsc::unbounded::<oneshot::Sender<ReferencesResult>>();
        cx.lsp
            .set_request_handler::<lsp::request::References, _, _>(move |_params, _| {
                let response_senders = response_senders.clone();
                async move {
                    let (sender, receiver) = oneshot::channel::<ReferencesResult>();
                    if response_senders.unbounded_send(sender).is_err() {
                        return Ok(None);
                    }
                    match receiver.await {
                        Ok(result) => result,
                        Err(_) => Ok(None),
                    }
                }
            });

        trigger_find_all_references(&mut cx);
        let slow_responder = response_receivers
            .next()
            .await
            .expect("slow references request should reach the server");

        cx.set_selections_state(&on_xyz);
        trigger_find_all_references(&mut cx);
        let fast_responder = response_receivers
            .next()
            .await
            .expect("new references request should reach the server");
        let buffer_uri = cx.buffer_lsp_url.clone();
        fast_responder
            .send(Ok(Some(references(buffer_uri.clone(), XYZ_REFERENCES))))
            .expect("send fast references");
        cx.run_until_parked();
        let popup = active_popup(&mut cx).expect("the fast query should open the popup");
        assert_eq!(
            popup_summary(&popup, &mut cx).0.as_ref(),
            "Symbol xyz Usages"
        );

        match slow_responder.send(Ok(Some(references(buffer_uri, ABC_REFERENCES)))) {
            Ok(()) => {}
            Err(_) => {
                // Dropping the superseded task closes its response channel before the server replies.
            }
        }
        cx.run_until_parked();

        let current_popup = active_popup(&mut cx).expect("popup should still be open");
        assert_eq!(current_popup.entity_id(), popup.entity_id());
        assert_eq!(
            popup_summary(&current_popup, &mut cx).0.as_ref(),
            "Symbol xyz Usages",
            "a stale response must not replace the newer result"
        );
        assert_eq!(notification_count(&mut cx), 0);
        assert_eq!(tooltip_text(&mut cx), None);
    }

    #[gpui::test]
    async fn test_references_timeout_is_reported_as_error(cx: &mut TestAppContext) {
        let mut cx = usage_cx(references_capability(), cx).await;
        cx.update(|_, cx| {
            settings::SettingsStore::update_global(cx, |store, cx| {
                store.update_user_settings(cx, &|settings: &mut settings::SettingsContent| {
                    settings.global_lsp_settings = Some(settings::GlobalLspSettingsContent {
                        request_timeout: Some(1),
                        ..Default::default()
                    });
                });
            });
        });
        cx.set_state(SOURCE);
        cx.lsp
            .set_request_handler::<lsp::request::References, _, _>(async move |_params, _| {
                std::future::pending::<anyhow::Result<Option<Vec<lsp::Location>>>>().await
            });

        trigger_find_all_references(&mut cx);
        assert_eq!(notification_count(&mut cx), 0);
        assert_eq!(tooltip_text(&mut cx), None);

        cx.executor().advance_clock(Duration::from_secs(2));
        cx.run_until_parked();

        assert!(active_popup(&mut cx).is_none());
        assert_eq!(
            tooltip_text(&mut cx),
            None,
            "a timed out request must not be reported as No usages"
        );
        assert_eq!(
            notification_count(&mut cx),
            1,
            "a timed out request should surface the LSP error"
        );
    }

    #[gpui::test]
    async fn test_empty_or_failed_references_do_not_wait_for_auxiliary_requests(
        cx: &mut TestAppContext,
    ) {
        let capabilities = lsp::ServerCapabilities {
            references_provider: Some(lsp::OneOf::Left(true)),
            definition_provider: Some(lsp::OneOf::Left(true)),
            document_symbol_provider: Some(lsp::OneOf::Left(true)),
            ..Default::default()
        };
        let mut cx = usage_cx(capabilities, cx).await;
        cx.set_state(SOURCE);

        let definitions_requests = Arc::new(AtomicUsize::new(0));
        let document_symbol_requests = Arc::new(AtomicUsize::new(0));
        let definitions_counter = definitions_requests.clone();
        cx.lsp
            .set_request_handler::<lsp::request::GotoDefinition, _, _>(move |_params, _| {
                definitions_counter.fetch_add(1, Ordering::SeqCst);
                std::future::pending::<anyhow::Result<Option<lsp::GotoDefinitionResponse>>>()
            });
        let symbols_counter = document_symbol_requests.clone();
        cx.lsp
            .set_request_handler::<lsp::request::DocumentSymbolRequest, _, _>(move |_params, _| {
                symbols_counter.fetch_add(1, Ordering::SeqCst);
                std::future::pending::<anyhow::Result<Option<lsp::DocumentSymbolResponse>>>()
            });

        type ReferencesResult = anyhow::Result<Option<Vec<lsp::Location>>>;
        let (response_senders, mut response_receivers) =
            mpsc::unbounded::<oneshot::Sender<ReferencesResult>>();
        cx.lsp
            .set_request_handler::<lsp::request::References, _, _>(move |_params, _| {
                let response_senders = response_senders.clone();
                async move {
                    let (sender, receiver) = oneshot::channel::<ReferencesResult>();
                    if response_senders.unbounded_send(sender).is_err() {
                        return Ok(None);
                    }
                    match receiver.await {
                        Ok(result) => result,
                        Err(_) => Ok(None),
                    }
                }
            });

        trigger_find_all_references(&mut cx);
        let empty_responder = response_receivers
            .next()
            .await
            .expect("references request should reach the server");
        assert_eq!(definitions_requests.load(Ordering::SeqCst), 0);
        assert_eq!(document_symbol_requests.load(Ordering::SeqCst), 0);
        empty_responder
            .send(Ok(Some(Vec::new())))
            .expect("send empty references");
        cx.run_until_parked();
        assert_eq!(tooltip_text(&mut cx).as_deref(), Some("No usages"));
        assert!(active_popup(&mut cx).is_none());
        assert_eq!(definitions_requests.load(Ordering::SeqCst), 0);
        assert_eq!(document_symbol_requests.load(Ordering::SeqCst), 0);

        trigger_find_all_references(&mut cx);
        let error_responder = response_receivers
            .next()
            .await
            .expect("second references request should reach the server");
        assert_eq!(definitions_requests.load(Ordering::SeqCst), 0);
        assert_eq!(document_symbol_requests.load(Ordering::SeqCst), 0);
        error_responder
            .send(Err(anyhow::anyhow!("test references failure")))
            .expect("send references error");
        cx.run_until_parked();
        assert!(active_popup(&mut cx).is_none());
        assert_eq!(
            tooltip_text(&mut cx),
            None,
            "the previous No usages hint must not survive a failed query"
        );
        assert_eq!(notification_count(&mut cx), 1);
        assert_eq!(definitions_requests.load(Ordering::SeqCst), 0);
        assert_eq!(document_symbol_requests.load(Ordering::SeqCst), 0);
    }

    #[gpui::test]
    async fn test_editing_the_buffer_invalidates_a_pending_usage_query(cx: &mut TestAppContext) {
        let mut cx = usage_cx(references_capability(), cx).await;
        cx.set_state(SOURCE);

        type ReferencesResult = anyhow::Result<Option<Vec<lsp::Location>>>;
        let (response_senders, mut response_receivers) =
            mpsc::unbounded::<oneshot::Sender<ReferencesResult>>();
        cx.lsp
            .set_request_handler::<lsp::request::References, _, _>(move |_params, _| {
                let response_senders = response_senders.clone();
                async move {
                    let (sender, receiver) = oneshot::channel::<ReferencesResult>();
                    if response_senders.unbounded_send(sender).is_err() {
                        return Ok(None);
                    }
                    match receiver.await {
                        Ok(result) => result,
                        Err(_) => Ok(None),
                    }
                }
            });

        trigger_find_all_references(&mut cx);
        let stale_responder = response_receivers
            .next()
            .await
            .expect("references request should reach the server");
        cx.update_editor(|editor, window, cx| {
            editor.insert("// edited\n", window, cx);
        });
        let buffer_uri = cx.buffer_lsp_url.clone();
        stale_responder
            .send(Ok(Some(references(buffer_uri, ABC_REFERENCES))))
            .expect("send stale references");
        cx.run_until_parked();

        assert!(
            active_popup(&mut cx).is_none(),
            "a response for an edited buffer must not open a popup"
        );
        assert_eq!(tooltip_text(&mut cx), None);
        assert_eq!(notification_count(&mut cx), 0);
    }

    #[allow(deprecated)]
    fn document_symbol(
        name: &str,
        kind: lsp::SymbolKind,
        start: lsp::Position,
        end: lsp::Position,
    ) -> lsp::DocumentSymbol {
        lsp::DocumentSymbol {
            name: name.to_string(),
            detail: None,
            kind,
            tags: None,
            deprecated: None,
            range: lsp::Range::new(start, end),
            selection_range: lsp::Range::new(start, end),
            children: None,
        }
    }

    #[gpui::test]
    async fn test_usage_popup_resolves_symbol_kind_from_document_symbols_on_demand(
        cx: &mut TestAppContext,
    ) {
        let capabilities = lsp::ServerCapabilities {
            references_provider: Some(lsp::OneOf::Left(true)),
            document_symbol_provider: Some(lsp::OneOf::Left(true)),
            ..Default::default()
        };
        let mut cx = usage_cx(capabilities, cx).await;
        cx.set_state(SOURCE);
        set_references_handler(&cx, ABC_REFERENCES);
        let document_symbol_requests = Arc::new(AtomicUsize::new(0));
        let symbols_counter = document_symbol_requests.clone();
        cx.lsp
            .set_request_handler::<lsp::request::DocumentSymbolRequest, _, _>(move |_params, _| {
                symbols_counter.fetch_add(1, Ordering::SeqCst);
                async move {
                    Ok(Some(lsp::DocumentSymbolResponse::Nested(vec![
                        document_symbol(
                            "abc",
                            lsp::SymbolKind::VARIABLE,
                            lsp::Position::new(1, 8),
                            lsp::Position::new(1, 11),
                        ),
                    ])))
                }
            });

        trigger_find_all_references(&mut cx);

        let popup = active_popup(&mut cx).expect("multiple usages should open the popup");
        assert_eq!(
            popup_summary(&popup, &mut cx).0.as_ref(),
            "Variable abc Usages"
        );
        assert_eq!(document_symbol_requests.load(Ordering::SeqCst), 1);
        assert_eq!(notification_count(&mut cx), 0);
    }
}
