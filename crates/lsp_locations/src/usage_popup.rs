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
    DismissEvent, Div, Entity, EventEmitter, FocusHandle, Focusable, IntoElement, ParentElement,
    SharedString, Styled, Subscription, Task, WeakEntity, Window, div, prelude::*,
};
use language::{Buffer, BufferSnapshot, Capability, SymbolKind};
use picker::{
    ErasedEditor, MatchLocation, Picker, PickerDelegate, PreviewBackend, PreviewLayout,
    PreviewSource, PreviewUpdate,
};
use project::{
    DocumentSymbol, Location, LocationLink, Project, ProjectPath, lsp_store::BufferSemanticTokens,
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
    total_usages: usize,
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

    let references = project.update(cx, |project, cx| project.references(&buffer, head, cx));
    let definitions = project.update(cx, |project, cx| project.definitions(&buffer, head, cx));
    let document_symbols = project.update(cx, |project, cx| project.document_symbols(&buffer, cx));
    let semantic_tokens = project.read(cx).lsp_store().update(cx, |lsp_store, cx| {
        lsp_store.semantic_tokens(buffer.clone(), cx)
    });
    let show_in_multibuffer = EditorSettings::get_global(cx).find_all_references_location
        == FindAllReferencesLocation::MultiBuffer;
    let workspace = workspace.downgrade();
    let editor = editor.downgrade();

    editor
        .update(cx, |_, cx| {
            cx.spawn_in(window, async move |editor, cx| {
                let (references, definitions, document_symbols, semantic_tokens) =
                    futures::join!(references, definitions, document_symbols, semantic_tokens);

                let references = match references {
                    Ok(Some(references)) => references,
                    Ok(None) => Vec::new(),
                    Err(error) => {
                        workspace
                            .update(cx, |workspace, cx| workspace.show_error(error, cx))
                            .ok();
                        return;
                    }
                };
                if references.is_empty() {
                    show_no_usages(editor, tooltip_anchor, cx);
                    return;
                }

                let definitions = match definitions {
                    Ok(definitions) => definitions.unwrap_or_default(),
                    Err(error) => {
                        log::error!("Failed to query definitions for usages: {error:#}");
                        Vec::new()
                    }
                };
                let document_symbols = match document_symbols {
                    Ok(symbols) => Some(symbols),
                    Err(error) => {
                        log::error!("Failed to query document symbols for usages: {error:#}");
                        None
                    }
                };
                let semantic_tokens = match semantic_tokens {
                    Ok(tokens) => Some(tokens),
                    Err(error) => {
                        log::error!("Failed to query semantic tokens for usages: {error:#}");
                        None
                    }
                };

                let symbol = cx.update(|_, cx| {
                    resolve_symbol_info(
                        &project,
                        &buffer,
                        head,
                        semantic_tokens.as_ref(),
                        document_symbols.as_deref(),
                        cx,
                    )
                });
                let Ok(symbol) = symbol else {
                    return;
                };
                let data =
                    cx.update(|_, cx| build_usage_data(&references, &definitions, symbol, cx));
                let Ok(data) = data else {
                    return;
                };
                if data.total_usages == 0 {
                    show_no_usages(editor, tooltip_anchor, cx);
                    return;
                }
                if data.total_usages == 1 {
                    if let Some(location) = data
                        .files
                        .iter()
                        .flat_map(|file| file.usages.iter())
                        .next()
                        .map(|usage| Location {
                            buffer: usage.buffer.clone(),
                            range: usage.anchor_range.clone(),
                        })
                    {
                        editor
                            .update_in(cx, |editor, window, cx| {
                                editor
                                    .open_location(location, false, window, cx)
                                    .detach_and_log_err(cx);
                            })
                            .ok();
                    }
                    return;
                }

                if show_in_multibuffer {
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
                        .ok();
                    return;
                }

                workspace
                    .update_in(cx, |workspace, window, cx| {
                        if let Some(popup) = workspace.active_modal::<UsagePopup>(cx) {
                            popup.update(cx, |_, cx| cx.emit(DismissEvent));
                        }
                        workspace.toggle_modal(window, cx, move |window, cx| {
                            UsagePopup::new(project, editor, data, window, cx)
                        });
                    })
                    .ok();
            })
            .detach();
        })
        .log_err();
    true
}

fn show_no_usages(editor: WeakEntity<Editor>, anchor: Anchor, cx: &mut AsyncWindowContext) {
    editor
        .update_in(cx, |editor, window, cx| {
            editor.show_usage_tooltip(anchor, i18n::tr!("No usages"), window, cx);
        })
        .ok();
}

fn resolve_symbol_info(
    project: &Entity<Project>,
    buffer: &Entity<Buffer>,
    head: BufferAnchor,
    tokens: Option<&BufferSemanticTokens>,
    document_symbols: Option<&[DocumentSymbol]>,
    cx: &mut App,
) -> UsageSymbolInfo {
    let buffer = buffer.read(cx);
    let snapshot = buffer.snapshot();
    let head_offset: usize = snapshot.summary_for_anchor(&head);

    if let Some(tokens) = tokens
        && let Some(tokens_by_server) = &tokens.tokens
    {
        let language_name = buffer.language().map(|language| language.name());
        for (server_id, server_tokens) in tokens_by_server {
            for token in server_tokens.iter() {
                let start: usize = snapshot.summary_for_anchor(&token.range.start);
                let end: usize = snapshot.summary_for_anchor(&token.range.end);
                if start <= head_offset && head_offset < end {
                    let type_name = project.read(cx).lsp_store().update(cx, |lsp_store, cx| {
                        lsp_store
                            .get_or_create_token_stylizer(*server_id, language_name.as_ref(), cx)
                            .and_then(|stylizer| {
                                stylizer.token_type_name(token.token_type).cloned()
                            })
                    });
                    if let Some(type_name) = type_name
                        && let Some(kind) = UsageSymbolType::from_semantic_token(type_name.as_ref())
                    {
                        let name = snapshot.text_for_range(start..end).collect::<String>();
                        return UsageSymbolInfo {
                            name: name.into(),
                            kind,
                        };
                    }
                }
            }
        }
    }

    if let Some(document_symbols) = document_symbols
        && let Some(symbol) = find_document_symbol_at(document_symbols, &snapshot, head_offset)
    {
        return UsageSymbolInfo {
            name: symbol.name.clone().into(),
            kind: UsageSymbolType::from_symbol_kind(symbol.kind),
        };
    }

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

fn build_usage_data(
    references: &[Location],
    definitions: &[LocationLink],
    symbol: UsageSymbolInfo,
    cx: &App,
) -> UsageData {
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
    let total_usages = files.iter().map(|file| file.usages.len()).sum();
    let title = format!(
        "{} {} {}",
        symbol.kind.label(),
        symbol.name,
        i18n::tr!("Usages")
    )
    .into();
    UsageData {
        title,
        files,
        total_usages,
    }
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
        let mut state = self.state.borrow_mut();
        state.selected_file = self.matches.get(index).copied();
        state.current_usage = 0;
        cx.notify();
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
