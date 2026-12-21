use std::{
    collections::{HashMap, VecDeque},
    ops::Range,
};

use editor::{
    Editor, EditorElement, EditorMode, EditorStyle, HighlightKey, MultiBufferOffset, RowExt as _,
    SizingBehavior, actions::MoveToEnd,
};
use gpui::{
    App, AppContext as _, Context, Entity, FontStyle, FontWeight, HighlightStyle,
    InteractiveElement, IntoElement, ParentElement, Render, StrikethroughStyle, Styled,
    Subscription, TextStyle, UnderlineStyle, Window, canvas, div, px, relative,
};
use language::language_settings::SoftWrap;
use terminal::{
    Cell, Color, Event as TerminalEvent, LogRow, LogRows, MouseInputMode, NamedColor, Terminal,
    TerminalBounds,
};
use terminal_view::terminal_element::convert_color;
use theme::ActiveTheme;

#[derive(Clone, Copy, Debug, PartialEq)]
struct CellStyle {
    foreground: Color,
    background: Color,
    bold: bool,
    italic: bool,
    underline: bool,
    strikeout: bool,
}

impl CellStyle {
    fn from_cell(cell: &Cell) -> Self {
        let mut foreground = cell.foreground();
        let mut background = cell.background();
        if cell.is_inverse() {
            std::mem::swap(&mut foreground, &mut background);
        }
        Self {
            foreground,
            background,
            bold: cell.is_bold(),
            italic: cell.is_italic(),
            underline: cell.has_underline(),
            strikeout: cell.has_strikeout(),
        }
    }

    fn is_default(self) -> bool {
        self.foreground == Color::Named(NamedColor::Foreground)
            && self.background == Color::Named(NamedColor::Background)
            && !self.bold
            && !self.italic
            && !self.underline
            && !self.strikeout
    }

    fn has_custom_background(self) -> bool {
        self.background != Color::Named(NamedColor::Background)
    }
}

#[derive(Clone, Debug, PartialEq)]
struct StyledSpan {
    range: Range<usize>,
    style: CellStyle,
}

#[derive(Default, PartialEq)]
struct LogicalLine {
    text: String,
    spans: Vec<StyledSpan>,
}

#[derive(PartialEq)]
struct CachedRow {
    text: String,
    spans: Vec<StyledSpan>,
    wrapped: bool,
}

#[derive(PartialEq)]
struct LogLine {
    line: LogicalLine,
    row_count: usize,
    stable: bool,
    history_group: Option<u64>,
}

impl LogLine {
    fn byte_len(&self) -> usize {
        self.line.text.len() + 1
    }
}

struct StyleSlot {
    key: usize,
    applied_ranges: usize,
}

struct HistoryGroup {
    assigned_lines: usize,
    total_ranges: usize,
    live_lines: usize,
    live_ranges: usize,
    applied_ranges: usize,
    has_stale: bool,
    slots: HashMap<HighlightStyle, StyleSlot>,
}

#[derive(Default)]
struct HighlightState {
    history_groups: HashMap<u64, HistoryGroup>,
    open_history_group: Option<u64>,
    next_history_group: u64,
    tail_slots: HashMap<HighlightStyle, StyleSlot>,
    free_keys: Vec<usize>,
    next_key: usize,
    history_live_ranges: usize,
    live_ranges: usize,
}

struct LogUpdate {
    edits: Vec<(Range<usize>, String)>,
    new_history_spans: Vec<(u64, CellStyle, Range<usize>)>,
    new_tail_spans: Vec<(CellStyle, Range<usize>)>,
    replacement_history_spans: Option<Vec<(u64, CellStyle, Range<usize>)>>,
    rebuild_history: bool,
}

const HISTORY_GROUP_MAX_LINES: usize = 512;
const HISTORY_GROUP_MAX_SPANS: usize = 2048;

fn push_span(spans: &mut Vec<StyledSpan>, range: Range<usize>, style: CellStyle) {
    if range.is_empty() || style.is_default() {
        return;
    }
    if let Some(last) = spans.last_mut()
        && last.style == style
        && last.range.end == range.start
    {
        last.range.end = range.end;
    } else {
        spans.push(StyledSpan { range, style });
    }
}

fn trim_trailing_spaces(line: &mut LogicalLine) {
    let trimmed_length = line.text.trim_end_matches(' ').len();
    line.text.truncate(trimmed_length);
    line.spans.retain_mut(|span| {
        if span.range.start >= trimmed_length {
            return false;
        }
        span.range.end = span.range.end.min(trimmed_length);
        span.range.start < span.range.end
    });
}

fn extract_row(row: &LogRow<'_>) -> CachedRow {
    let mut text = String::new();
    let mut spans = Vec::new();
    let mut wrapped = false;

    for indexed_cell in row.cells() {
        wrapped |= indexed_cell.is_wrapped();
        if indexed_cell.is_wide_char_spacer() || indexed_cell.is_leading_wide_char_spacer() {
            continue;
        }
        let style = CellStyle::from_cell(&indexed_cell.cell);
        let start = text.len();
        let character = match indexed_cell.character() {
            '\t' => ' ',
            character => character,
        };
        text.push(character);
        if let Some(extra_characters) = indexed_cell.zerowidth() {
            text.extend(extra_characters);
        }
        push_span(&mut spans, start..text.len(), style);
    }

    CachedRow {
        text,
        spans,
        wrapped,
    }
}

fn build_log_lines(
    total_rows: usize,
    start_row: usize,
    trusted_prefix: usize,
    current_history: usize,
    cached_rows: &VecDeque<CachedRow>,
    fresh_rows: &[CachedRow],
) -> Vec<LogLine> {
    let mut lines = Vec::new();
    let mut line = LogicalLine::default();
    let mut row_count = 0usize;

    for index in start_row..total_rows {
        let row = if index < trusted_prefix {
            let Some(row) = cached_rows.get(index) else {
                continue;
            };
            row
        } else {
            let Some(row) = fresh_rows.get(index - trusted_prefix) else {
                continue;
            };
            row
        };

        let offset = line.text.len();
        for span in &row.spans {
            push_span(
                &mut line.spans,
                range_shift(span.range.clone(), offset),
                span.style,
            );
        }
        line.text.push_str(&row.text);
        row_count += 1;

        if !row.wrapped {
            trim_trailing_spaces(&mut line);
            lines.push(LogLine {
                line: std::mem::take(&mut line),
                row_count,
                stable: index + 1 <= current_history,
                history_group: None,
            });
            row_count = 0;
        }
    }

    lines
}

fn range_shift(range: Range<usize>, offset: usize) -> Range<usize> {
    range.start + offset..range.end + offset
}

fn allocate_highlight_key(state: &mut HighlightState) -> usize {
    if let Some(key) = state.free_keys.pop() {
        key
    } else {
        let key = state.next_key;
        state.next_key += 1;
        key
    }
}

impl HighlightState {
    fn assign_history_group(&mut self, line: &mut LogLine) {
        let span_count = line.line.spans.len();
        let can_append = self
            .open_history_group
            .and_then(|group_id| self.history_groups.get(&group_id))
            .is_some_and(|group| {
                !group.has_stale
                    && group.live_lines > 0
                    && group.assigned_lines < HISTORY_GROUP_MAX_LINES
                    && group.total_ranges + span_count <= HISTORY_GROUP_MAX_SPANS
            });
        let group_id = match (can_append, self.open_history_group) {
            (true, Some(group_id)) => group_id,
            _ => {
                let id = self.next_history_group;
                self.next_history_group += 1;
                self.history_groups.insert(
                    id,
                    HistoryGroup {
                        assigned_lines: 0,
                        total_ranges: 0,
                        live_lines: 0,
                        live_ranges: 0,
                        applied_ranges: 0,
                        has_stale: false,
                        slots: HashMap::default(),
                    },
                );
                self.open_history_group = Some(id);
                id
            }
        };

        line.history_group = Some(group_id);
        if let Some(group) = self.history_groups.get_mut(&group_id) {
            group.assigned_lines += 1;
            group.total_ranges += span_count;
            group.live_lines += 1;
            group.live_ranges += span_count;
        }
    }

    fn remove_stable_line(&mut self, line: &LogLine) {
        let Some(group_id) = line.history_group else {
            return;
        };
        if let Some(group) = self.history_groups.get_mut(&group_id) {
            group.live_lines = group.live_lines.saturating_sub(1);
            group.live_ranges = group.live_ranges.saturating_sub(line.line.spans.len());
            group.has_stale = true;
        }
    }
}

pub(crate) struct RunLogView {
    terminal: Entity<Terminal>,
    editor: Entity<Editor>,
    word_wrap: bool,
    needs_sync: bool,
    row_ids: VecDeque<usize>,
    row_cache: VecDeque<CachedRow>,
    grid_columns: usize,
    grid_screen_lines: usize,
    lines: VecDeque<LogLine>,
    stable_line_count: usize,
    stable_prefix_rows: usize,
    stable_prefix_bytes: usize,
    rendered_len: usize,
    highlight_state: HighlightState,
    #[cfg(test)]
    full_history_scan_count: usize,
    #[cfg(test)]
    extracted_row_count: usize,
    _terminal_subscription: Subscription,
}

impl RunLogView {
    pub(crate) fn new(
        terminal: Entity<Terminal>,
        word_wrap: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let editor = cx.new(|cx| {
            let mut editor = Editor::multi_line(window, cx);
            editor.set_mode(EditorMode::Full {
                scale_ui_elements_with_buffer_font_size: true,
                show_active_line_background: false,
                sizing_behavior: SizingBehavior::ExcludeOverscrollMargin,
            });
            editor.set_read_only(true);
            editor.set_input_enabled(false);
            editor.hide_minimap_by_default(window, cx);
            editor.set_show_gutter(false, cx);
            editor.set_show_line_numbers(false, cx);
            editor.set_show_git_diff_gutter(false, cx);
            editor.set_show_code_actions(false, cx);
            editor.set_show_runnables(false, cx);
            editor.set_show_breakpoints(false, cx);
            editor.set_show_bookmarks(false, cx);
            editor.set_show_wrap_guides(false, cx);
            editor.set_show_indent_guides(false, cx);
            editor.set_show_edit_predictions(Some(false), window, cx);
            editor.set_autoindent(false);
            editor.set_use_autoclose(false);
            editor.set_use_modal_editing(false);
            editor.disable_mouse_wheel_zoom();
            editor.set_soft_wrap_mode(soft_wrap_mode(word_wrap), cx);
            editor
        });
        let terminal_subscription =
            cx.subscribe(&terminal, |this, _terminal, event, cx| match event {
                TerminalEvent::Wakeup | TerminalEvent::OutputReplaced => {
                    this.needs_sync = true;
                    cx.notify();
                }
                _ => {}
            });
        Self {
            terminal,
            editor,
            word_wrap,
            needs_sync: true,
            row_ids: VecDeque::new(),
            row_cache: VecDeque::new(),
            grid_columns: 0,
            grid_screen_lines: 0,
            lines: VecDeque::new(),
            stable_line_count: 0,
            stable_prefix_rows: 0,
            stable_prefix_bytes: 0,
            rendered_len: 0,
            highlight_state: HighlightState::default(),
            #[cfg(test)]
            full_history_scan_count: 0,
            #[cfg(test)]
            extracted_row_count: 0,
            _terminal_subscription: terminal_subscription,
        }
    }

    pub(crate) fn word_wrap(&self) -> bool {
        self.word_wrap
    }

    pub(crate) fn set_word_wrap(
        &mut self,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.word_wrap == enabled {
            return;
        }
        let (at_end, scroll_position) = self.editor_view_state(window, cx);
        self.word_wrap = enabled;
        self.editor.update(cx, |editor, cx| {
            editor.set_soft_wrap_mode(soft_wrap_mode(enabled), cx);
            if at_end {
                editor.move_to_end(&MoveToEnd, window, cx);
            } else {
                let _was_scrolled = editor.set_scroll_position(scroll_position, window, cx);
            }
        });
        cx.notify();
    }

    pub(crate) fn scroll_to_end(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |editor, cx| {
            editor.move_to_end(&MoveToEnd, window, cx);
        });
        cx.notify();
    }

    pub(crate) fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.terminal.update(cx, |terminal, cx| {
            terminal.clear();
            terminal.sync(MouseInputMode::LocalSelection, window, cx);
        });
        self.needs_sync = true;
        self.sync_if_needed(window, cx);
        cx.notify();
    }

    fn editor_view_state(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (bool, gpui::Point<f64>) {
        self.editor.update(cx, |editor, cx| {
            let scroll_position = editor.scroll_position(cx);
            let at_end = if editor.is_empty(cx) {
                true
            } else {
                let max_row = editor
                    .snapshot(window, cx)
                    .display_snapshot
                    .max_point()
                    .row()
                    .as_f64();
                let visible_lines = editor.visible_line_count().unwrap_or(0.);
                let max_scroll_top = (max_row - visible_lines + 1.).max(0.);
                scroll_position.y >= max_scroll_top - 0.01
            };
            (at_end, scroll_position)
        })
    }

    fn sync_if_needed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.needs_sync {
            // Clear before syncing so an event raised during sync can mark the view dirty again.
            self.needs_sync = false;
            self.sync_from_terminal(window, cx);
        }
    }

    fn sync_from_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.terminal.update(cx, |terminal, cx| {
            terminal.sync(MouseInputMode::LocalSelection, window, cx);
        });
        #[cfg(test)]
        {
            self.full_history_scan_count += 1;
        }

        let terminal = self.terminal.clone();
        let update = terminal.read_with(cx, |terminal, _cx| {
            terminal.with_log_rows(|rows| self.apply_terminal_rows(rows))
        });
        let Some(update) = update else {
            return;
        };

        let (at_end, scroll_position) = self.editor_view_state(window, cx);
        let theme = cx.theme().clone();
        let editor = self.editor.clone();
        let mut highlight_state = std::mem::take(&mut self.highlight_state);

        editor.update(cx, |editor, cx| {
            let LogUpdate {
                edits,
                new_history_spans,
                new_tail_spans,
                replacement_history_spans,
                rebuild_history,
            } = update;
            if !edits.is_empty() {
                editor.set_read_only(false);
                editor.edit(
                    edits.into_iter().map(|(range, text)| {
                        (
                            MultiBufferOffset(range.start)..MultiBufferOffset(range.end),
                            text,
                        )
                    }),
                    cx,
                );
                editor.set_read_only(true);
            }

            let dead_groups: Vec<u64> = highlight_state
                .history_groups
                .iter()
                .filter(|(_, group)| group.live_lines == 0)
                .map(|(group_id, _)| *group_id)
                .collect();
            for group_id in dead_groups {
                if let Some(group) = highlight_state.history_groups.remove(&group_id) {
                    for slot in group.slots.values() {
                        editor.clear_highlights(HighlightKey::ConsoleAnsiHighlight(slot.key), cx);
                        highlight_state.free_keys.push(slot.key);
                    }
                }
            }

            if rebuild_history {
                let mut old_keys = Vec::new();
                for group in highlight_state.history_groups.values_mut() {
                    for slot in std::mem::take(&mut group.slots).values() {
                        old_keys.push(slot.key);
                    }
                    group.applied_ranges = 0;
                }
                for key in old_keys {
                    editor.clear_highlights(HighlightKey::ConsoleAnsiHighlight(key), cx);
                    highlight_state.free_keys.push(key);
                }
            }

            let old_tail_slots = std::mem::take(&mut highlight_state.tail_slots);
            for slot in old_tail_slots.values() {
                editor.clear_highlights(HighlightKey::ConsoleAnsiHighlight(slot.key), cx);
                highlight_state.free_keys.push(slot.key);
            }

            let spans_exist = (!rebuild_history && !new_history_spans.is_empty())
                || rebuild_history
                    && replacement_history_spans
                        .as_ref()
                        .is_some_and(|spans| !spans.is_empty())
                || !new_tail_spans.is_empty();
            if spans_exist {
                let buffer = editor.buffer().read(cx).snapshot(cx);
                let mut grouped: HashMap<(Option<u64>, HighlightStyle), Vec<_>> = HashMap::new();
                let push_spans =
                    |target: Option<u64>,
                     style: &CellStyle,
                     range: &Range<usize>,
                     grouped: &mut HashMap<(Option<u64>, HighlightStyle), Vec<_>>| {
                        let foreground = convert_color(&style.foreground, &theme);
                        let underline = style.underline.then(|| UnderlineStyle {
                            thickness: px(1.),
                            color: Some(foreground),
                            wavy: false,
                        });
                        let strikethrough = style.strikeout.then(|| StrikethroughStyle {
                            thickness: px(1.),
                            color: Some(foreground),
                        });
                        let highlight = HighlightStyle {
                            color: Some(foreground),
                            background_color: style
                                .has_custom_background()
                                .then(|| convert_color(&style.background, &theme)),
                            font_weight: style.bold.then_some(FontWeight::BOLD),
                            font_style: style.italic.then_some(FontStyle::Italic),
                            underline,
                            strikethrough,
                            ..Default::default()
                        };
                        let anchors = buffer.anchor_after(MultiBufferOffset(range.start))
                            ..buffer.anchor_before(MultiBufferOffset(range.end));
                        grouped
                            .entry((target, highlight))
                            .or_default()
                            .push(anchors);
                    };

                if rebuild_history {
                    if let Some(spans) = replacement_history_spans.as_deref() {
                        for (group_id, style, range) in spans {
                            push_spans(Some(*group_id), style, range, &mut grouped);
                        }
                    }
                } else {
                    for (group_id, style, range) in &new_history_spans {
                        push_spans(Some(*group_id), style, range, &mut grouped);
                    }
                }
                for (style, range) in &new_tail_spans {
                    push_spans(None, style, range, &mut grouped);
                }

                for ((history_group, style), ranges) in grouped {
                    let added = ranges.len();
                    if let Some(group_id) = history_group {
                        let has_style = highlight_state
                            .history_groups
                            .get(&group_id)
                            .is_some_and(|group| group.slots.contains_key(&style));
                        if !has_style {
                            let key = allocate_highlight_key(&mut highlight_state);
                            if let Some(group) = highlight_state.history_groups.get_mut(&group_id) {
                                group.slots.insert(
                                    style,
                                    StyleSlot {
                                        key,
                                        applied_ranges: 0,
                                    },
                                );
                            }
                        }
                        let key = highlight_state
                            .history_groups
                            .get(&group_id)
                            .and_then(|group| group.slots.get(&style))
                            .map(|slot| slot.key);
                        if let Some(key) = key {
                            editor.highlight_text_key(
                                HighlightKey::ConsoleAnsiHighlight(key),
                                ranges,
                                style,
                                true,
                                cx,
                            );
                            if let Some(group) = highlight_state.history_groups.get_mut(&group_id) {
                                if let Some(slot) = group.slots.get_mut(&style) {
                                    slot.applied_ranges += added;
                                }
                                group.applied_ranges += added;
                            }
                        }
                    } else {
                        let has_style = highlight_state.tail_slots.contains_key(&style);
                        if !has_style {
                            let key = allocate_highlight_key(&mut highlight_state);
                            highlight_state.tail_slots.insert(
                                style,
                                StyleSlot {
                                    key,
                                    applied_ranges: 0,
                                },
                            );
                        }
                        if let Some(key) =
                            highlight_state.tail_slots.get(&style).map(|slot| slot.key)
                        {
                            editor.highlight_text_key(
                                HighlightKey::ConsoleAnsiHighlight(key),
                                ranges,
                                style,
                                true,
                                cx,
                            );
                            if let Some(slot) = highlight_state.tail_slots.get_mut(&style) {
                                slot.applied_ranges += added;
                            }
                        }
                    }
                }
            }

            if at_end {
                editor.move_to_end(&MoveToEnd, window, cx);
            } else {
                let _was_scrolled = editor.set_scroll_position(scroll_position, window, cx);
            }
        });
        self.highlight_state = highlight_state;
    }

    fn apply_terminal_rows(&mut self, rows: LogRows<'_>) -> Option<LogUpdate> {
        let columns = rows.columns();
        let screen_lines = rows.screen_lines();
        let current_len = rows.len();
        let current_history = current_len.saturating_sub(screen_lines);
        let layout_changed = self.grid_columns != columns || self.grid_screen_lines != screen_lines;
        let previous_len = self.row_ids.len();
        let previous_history = previous_len.saturating_sub(self.grid_screen_lines);

        let mut drop_old = previous_len;
        let mut keep = 0usize;
        let mut fallback_rebuild = true;
        if !layout_changed && previous_len > 0 && current_len > 0 {
            if current_len > previous_len {
                let old_last_matches = self.row_ids.back().copied().is_some_and(|old_last| {
                    rows.row_at(previous_len - 1)
                        .is_some_and(|row| row.id() == old_last)
                });
                if rows
                    .row_at(0)
                    .is_some_and(|row| row.id() == self.row_ids[0])
                    && old_last_matches
                {
                    drop_old = 0;
                    keep = previous_len;
                    fallback_rebuild = false;
                }
            } else if current_len == previous_len && current_history == previous_history {
                if let Some(first) = rows.row_at(0).map(|row| row.id()) {
                    if let Some(position) = self.row_ids.iter().position(|id| *id == first) {
                        let candidate_keep = previous_len - position;
                        let prefix_end_matches = candidate_keep > 0
                            && rows
                                .row_at(candidate_keep - 1)
                                .is_some_and(|row| row.id() == self.row_ids[previous_len - 1]);
                        let prefix_middle_matches = candidate_keep <= 2
                            || rows.row_at(candidate_keep / 2).is_some_and(|row| {
                                row.id() == self.row_ids[position + candidate_keep / 2]
                            });
                        if prefix_end_matches && prefix_middle_matches {
                            drop_old = position;
                            keep = candidate_keep;
                            fallback_rebuild = false;
                        }
                    }
                }
            }
        }
        if !fallback_rebuild {
            let retained_history = previous_history.saturating_sub(drop_old);
            let current_trusted = keep.min(retained_history).min(current_history);
            let history_matches = current_trusted == 0
                || [
                    0,
                    current_trusted / 4,
                    current_trusted / 2,
                    current_trusted * 3 / 4,
                    current_trusted - 1,
                ]
                .into_iter()
                .all(|index| {
                    rows.row_at(index).is_some_and(|row| {
                        self.row_cache
                            .get(drop_old + index)
                            .is_some_and(|cached| extract_row(&row).eq(cached))
                    })
                });
            if !history_matches {
                fallback_rebuild = true;
                drop_old = previous_len;
                keep = 0;
            }
        }
        if fallback_rebuild {
            drop_old = previous_len;
            keep = 0;
        }

        let retained_history = previous_history.saturating_sub(drop_old);
        let mut trusted_prefix = if layout_changed {
            0
        } else {
            keep.min(retained_history).min(current_history)
        };
        self.row_cache.drain(..drop_old.min(self.row_cache.len()));
        trusted_prefix = trusted_prefix.min(self.row_cache.len());
        if layout_changed {
            self.row_cache.clear();
            trusted_prefix = 0;
        }

        let mut fresh_rows = Vec::with_capacity(current_len.saturating_sub(trusted_prefix));
        for index in trusted_prefix..current_len {
            if let Some(row) = rows.row_at(index) {
                fresh_rows.push(extract_row(&row));
            }
        }
        #[cfg(test)]
        {
            self.extracted_row_count += fresh_rows.len();
        }

        if fallback_rebuild {
            self.row_ids.clear();
            for index in 0..current_len {
                if let Some(row) = rows.row_at(index) {
                    self.row_ids.push_back(row.id());
                }
            }
        } else if current_len > previous_len {
            for index in previous_len..current_len {
                if let Some(row) = rows.row_at(index) {
                    self.row_ids.push_back(row.id());
                }
            }
        } else if drop_old > 0 {
            for _ in 0..drop_old {
                self.row_ids.pop_front();
            }
            for index in keep..current_len {
                if let Some(row) = rows.row_at(index) {
                    self.row_ids.push_back(row.id());
                }
            }
        }

        let old_total_len = self.rendered_len;
        let mut front_bytes = 0usize;
        let mut removed_tail_bytes = 0usize;
        let mut live_ranges = self.highlight_state.live_ranges;
        let mut history_live_ranges = self.highlight_state.history_live_ranges;
        let mut remaining = drop_old;
        let mut straddled = false;
        let mut straddled_line = None;

        while remaining > 0 {
            let Some(front) = self.lines.front() else {
                break;
            };
            let row_count = front.row_count;
            let Some(line) = self.lines.pop_front() else {
                break;
            };
            live_ranges = live_ranges.saturating_sub(line.line.spans.len());
            if line.stable {
                history_live_ranges = history_live_ranges.saturating_sub(line.line.spans.len());
                self.highlight_state.remove_stable_line(&line);
                self.stable_line_count = self.stable_line_count.saturating_sub(1);
                self.stable_prefix_rows = self.stable_prefix_rows.saturating_sub(line.row_count);
                self.stable_prefix_bytes = self.stable_prefix_bytes.saturating_sub(line.byte_len());
            }
            if row_count <= remaining {
                remaining -= row_count;
                front_bytes += line.byte_len();
            } else {
                removed_tail_bytes += line.byte_len();
                straddled = true;
                straddled_line = Some(line);
                break;
            }
        }

        let mut kept_lines = 0usize;
        let mut kept_rows = 0usize;
        let mut kept_bytes = 0usize;
        if !straddled && remaining == 0 {
            if self.stable_prefix_rows <= trusted_prefix {
                kept_lines = self.stable_line_count;
                kept_rows = self.stable_prefix_rows;
                kept_bytes = self.stable_prefix_bytes;
            } else {
                for line in &self.lines {
                    if !line.stable || kept_rows + line.row_count > trusted_prefix {
                        break;
                    }
                    kept_rows += line.row_count;
                    kept_lines += 1;
                    kept_bytes += line.byte_len();
                }
            }
        }

        let mut old_tail_lines = Vec::new();
        while self.lines.len() > kept_lines {
            let Some(line) = self.lines.pop_back() else {
                break;
            };
            removed_tail_bytes += line.byte_len();
            live_ranges = live_ranges.saturating_sub(line.line.spans.len());
            if line.stable {
                history_live_ranges = history_live_ranges.saturating_sub(line.line.spans.len());
                self.highlight_state.remove_stable_line(&line);
                self.stable_line_count = self.stable_line_count.saturating_sub(1);
                self.stable_prefix_rows = self.stable_prefix_rows.saturating_sub(line.row_count);
                self.stable_prefix_bytes = self.stable_prefix_bytes.saturating_sub(line.byte_len());
            }
            old_tail_lines.push(line);
        }
        old_tail_lines.reverse();
        if let Some(line) = straddled_line {
            old_tail_lines.insert(0, line);
        }
        let mut new_tail_lines = build_log_lines(
            current_len,
            kept_rows,
            trusted_prefix,
            current_history,
            &self.row_cache,
            &fresh_rows,
        );
        while new_tail_lines
            .last()
            .is_some_and(|line| line.line.text.trim_end_matches(' ').is_empty())
        {
            new_tail_lines.pop();
        }

        let common_count = if kept_bytes > 0 && !layout_changed {
            old_tail_lines
                .iter()
                .zip(new_tail_lines.iter())
                .take_while(|(old, new)| old.line == new.line && old.row_count == new.row_count)
                .count()
        } else {
            0
        };
        let common_bytes: usize = old_tail_lines[..common_count]
            .iter()
            .map(LogLine::byte_len)
            .sum();
        removed_tail_bytes = removed_tail_bytes.saturating_sub(common_bytes);
        debug_assert_eq!(
            front_bytes + kept_bytes + removed_tail_bytes + common_bytes,
            old_total_len
        );

        let mut new_tail_text = String::new();
        let mut new_history_spans = Vec::new();
        let mut new_tail_spans = Vec::new();
        let mut tail_offset = kept_bytes;
        let mut new_stable_lines = 0usize;
        let mut new_stable_rows = 0usize;
        let mut new_stable_bytes = 0usize;
        let force_rebuild_history = layout_changed || (kept_lines == 0 && old_total_len > 0);
        for (index, line) in new_tail_lines.iter_mut().enumerate() {
            if line.stable {
                self.highlight_state.assign_history_group(line);
                history_live_ranges += line.line.spans.len();
                new_stable_lines += 1;
                new_stable_rows += line.row_count;
                new_stable_bytes += line.byte_len();
            }
            let history_group = line.history_group;
            let span_count = line.line.spans.len();
            for span in &line.line.spans {
                let range = (tail_offset + span.range.start)..(tail_offset + span.range.end);
                if line.stable {
                    if !force_rebuild_history {
                        if let Some(group_id) = history_group {
                            new_history_spans.push((group_id, span.style, range));
                        }
                    }
                } else {
                    new_tail_spans.push((span.style, range));
                }
            }
            if index >= common_count {
                new_tail_text.push_str(&line.line.text);
                new_tail_text.push('\n');
            }
            tail_offset += line.line.text.len() + 1;
            live_ranges += span_count;
        }
        self.stable_line_count += new_stable_lines;
        self.stable_prefix_rows += new_stable_rows;
        self.stable_prefix_bytes += new_stable_bytes;

        self.row_cache.truncate(trusted_prefix);
        let fresh_history_count = current_history.saturating_sub(trusted_prefix);
        fresh_rows.truncate(fresh_history_count);
        self.row_cache.extend(fresh_rows);
        self.grid_columns = columns;
        self.grid_screen_lines = screen_lines;

        let tail_start = front_bytes + kept_bytes + common_bytes;
        let mut edits = Vec::new();
        if kept_bytes == 0 && front_bytes > 0 {
            edits.push((0..old_total_len, new_tail_text.clone()));
        } else {
            if front_bytes > 0 {
                edits.push((0..front_bytes, String::new()));
            }
            if tail_start < old_total_len || !new_tail_text.is_empty() {
                edits.push((tail_start..old_total_len, new_tail_text.clone()));
            }
        }

        self.lines.extend(new_tail_lines);
        self.rendered_len = kept_bytes + common_bytes + new_tail_text.len();
        self.highlight_state.live_ranges = live_ranges;
        self.highlight_state.history_live_ranges = history_live_ranges;

        let replacement_history_spans = if force_rebuild_history {
            let mut spans = Vec::new();
            let mut offset = 0usize;
            for line in &self.lines {
                if line.stable {
                    if let Some(group_id) = line.history_group {
                        for span in &line.line.spans {
                            spans.push((
                                group_id,
                                span.style,
                                (offset + span.range.start)..(offset + span.range.end),
                            ));
                        }
                    }
                }
                offset += line.line.text.len() + 1;
            }
            Some(spans)
        } else {
            None
        };

        Some(LogUpdate {
            edits,
            new_history_spans,
            new_tail_spans,
            replacement_history_spans,
            rebuild_history: force_rebuild_history,
        })
    }

    fn editor_style(cx: &App) -> EditorStyle {
        let theme = cx.theme();
        let settings = theme::theme_settings(cx);
        let font = settings.buffer_font(cx);
        let text_style = TextStyle {
            color: theme.colors().terminal_foreground,
            font_family: font.family.clone(),
            font_features: font.features.clone(),
            font_size: settings.buffer_font_size(cx).into(),
            font_weight: font.weight,
            line_height: relative(1.3).into(),
            ..Default::default()
        };
        EditorStyle {
            background: theme.colors().terminal_ansi_background,
            local_player: theme.players().local(),
            text: text_style,
            scrollbar_width: ui::EDITOR_SCROLLBAR_WIDTH,
            ..Default::default()
        }
    }

    #[cfg(test)]
    pub(crate) fn editor(&self) -> &Entity<Editor> {
        &self.editor
    }

    #[cfg(test)]
    pub(crate) fn highlight_count(&self) -> usize {
        self.highlight_state.live_ranges
    }

    #[cfg(test)]
    pub(crate) fn highlight_key_count(&self) -> usize {
        self.highlight_state
            .history_groups
            .values()
            .map(|group| group.slots.len())
            .sum::<usize>()
            + self.highlight_state.tail_slots.len()
    }

    #[cfg(test)]
    pub(crate) fn full_history_scan_count(&self) -> usize {
        self.full_history_scan_count
    }

    #[cfg(test)]
    pub(crate) fn extracted_row_count(&self) -> usize {
        self.extracted_row_count
    }

    #[cfg(test)]
    pub(crate) fn editor_style_for_test(cx: &App) -> EditorStyle {
        Self::editor_style(cx)
    }
}

fn soft_wrap_mode(enabled: bool) -> SoftWrap {
    if enabled {
        SoftWrap::EditorWidth
    } else {
        SoftWrap::None
    }
}

impl Render for RunLogView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_if_needed(window, cx);
        let terminal = self.terminal.clone();
        div()
            .size_full()
            .relative()
            .debug_selector(|| "run-log-view".into())
            .child(EditorElement::new(&self.editor, Self::editor_style(cx)))
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let text_style = Self::editor_style(cx).text;
                        let font_size = text_style.font_size.to_pixels(window.rem_size());
                        let font_id = cx.text_system().resolve_font(&text_style.font());
                        let cell_width = cx
                            .text_system()
                            .advance(font_id, font_size, 'm')
                            .map(|advance| advance.width)
                            .unwrap_or(font_size * 0.6);
                        let line_height = text_style.line_height_in_pixels(window.rem_size());
                        let terminal_bounds = TerminalBounds::new(line_height, cell_width, bounds);
                        terminal.update(cx, |terminal, cx| {
                            terminal.set_size(terminal_bounds);
                            terminal.sync(MouseInputMode::LocalSelection, window, cx);
                        });
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
    }
}
