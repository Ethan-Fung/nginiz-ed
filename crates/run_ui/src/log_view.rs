use std::ops::Range;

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
    Cell, Color, Event as TerminalEvent, IndexedCell, MouseInputMode, NamedColor, Terminal,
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

#[derive(Default)]
struct LogicalLine {
    text: String,
    spans: Vec<StyledSpan>,
}

#[derive(Default)]
struct ExtractedLog {
    text: String,
    spans: Vec<StyledSpan>,
}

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

fn extract_log(cells: impl Iterator<Item = IndexedCell>) -> ExtractedLog {
    let mut lines = Vec::new();
    let mut line = LogicalLine::default();
    let mut current_row: Option<i32> = None;
    let mut row_text = String::new();
    let mut row_spans = Vec::new();
    let mut row_wrapped = false;

    let finish_row = |line: &mut LogicalLine,
                      row_text: &mut String,
                      row_spans: &mut Vec<StyledSpan>,
                      row_wrapped: &mut bool,
                      lines: &mut Vec<LogicalLine>| {
        let offset = line.text.len();
        for span in row_spans.drain(..) {
            push_span(&mut line.spans, range_shift(span.range, offset), span.style);
        }
        line.text.push_str(row_text);
        row_text.clear();
        let wrapped = std::mem::take(row_wrapped);
        if !wrapped {
            trim_trailing_spaces(line);
            lines.push(std::mem::take(line));
        }
    };

    for indexed_cell in cells {
        let row = indexed_cell.point.line;
        if current_row.is_some_and(|current| current != row) {
            finish_row(
                &mut line,
                &mut row_text,
                &mut row_spans,
                &mut row_wrapped,
                &mut lines,
            );
        }
        current_row = Some(row);
        row_wrapped |= indexed_cell.is_wrapped();
        if indexed_cell.is_wide_char_spacer() || indexed_cell.is_leading_wide_char_spacer() {
            continue;
        }
        let style = CellStyle::from_cell(&indexed_cell.cell);
        let start = row_text.len();
        let character = match indexed_cell.character() {
            '\t' => ' ',
            character => character,
        };
        row_text.push(character);
        if let Some(extra_characters) = indexed_cell.zerowidth() {
            row_text.extend(extra_characters);
        }
        push_span(&mut row_spans, start..row_text.len(), style);
    }

    if current_row.is_some() {
        finish_row(
            &mut line,
            &mut row_text,
            &mut row_spans,
            &mut row_wrapped,
            &mut lines,
        );
    } else if !line.text.is_empty() {
        trim_trailing_spaces(&mut line);
        lines.push(line);
    }

    let Some(last_content_line) = lines
        .iter()
        .rposition(|line| !line.text.trim_end_matches(' ').is_empty())
    else {
        return ExtractedLog::default();
    };
    lines.truncate(last_content_line + 1);

    let mut extracted = ExtractedLog::default();
    for line in lines {
        let offset = extracted.text.len();
        for span in line.spans {
            push_span(
                &mut extracted.spans,
                range_shift(span.range, offset),
                span.style,
            );
        }
        extracted.text.push_str(&line.text);
        extracted.text.push('\n');
    }
    extracted
}

fn range_shift(range: Range<usize>, offset: usize) -> Range<usize> {
    range.start + offset..range.end + offset
}

pub(crate) struct RunLogView {
    terminal: Entity<Terminal>,
    editor: Entity<Editor>,
    word_wrap: bool,
    last_text: Option<String>,
    needs_sync: bool,
    highlight_count: usize,
    #[cfg(test)]
    full_history_scan_count: usize,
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
            last_text: None,
            needs_sync: true,
            highlight_count: 0,
            #[cfg(test)]
            full_history_scan_count: 0,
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
        self.last_text = None;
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
        let extracted = self.terminal.read_with(cx, |terminal, _cx| {
            terminal.with_all_cells(|cells| extract_log(cells))
        });
        if self.last_text.as_deref() == Some(extracted.text.as_str()) {
            return;
        }
        let (at_end, scroll_position) = self.editor_view_state(window, cx);
        let previous_highlight_count = self.highlight_count;
        let new_highlight_count = extracted.spans.len();
        let text = extracted.text.clone();
        let theme = cx.theme().clone();
        self.editor.update(cx, |editor, cx| {
            editor.set_read_only(false);
            editor.set_text(text.clone(), window, cx);
            editor.set_read_only(true);
            for index in 0..previous_highlight_count {
                let key = HighlightKey::ConsoleAnsiHighlight(index);
                editor.clear_highlights(key, cx);
                editor.clear_background_highlights(key, cx);
            }
            let buffer = editor.buffer().read(cx).snapshot(cx);
            for (index, span) in extracted.spans.iter().enumerate() {
                let key = HighlightKey::ConsoleAnsiHighlight(index);
                let range = buffer.anchor_after(MultiBufferOffset(span.range.start))
                    ..buffer.anchor_before(MultiBufferOffset(span.range.end));
                let foreground = convert_color(&span.style.foreground, &theme);
                let underline = span.style.underline.then(|| UnderlineStyle {
                    thickness: px(1.),
                    color: Some(foreground),
                    wavy: false,
                });
                let strikethrough = span.style.strikeout.then(|| StrikethroughStyle {
                    thickness: px(1.),
                    color: Some(foreground),
                });
                let highlight = HighlightStyle {
                    color: Some(foreground),
                    font_weight: span.style.bold.then_some(FontWeight::BOLD),
                    font_style: span.style.italic.then_some(FontStyle::Italic),
                    underline,
                    strikethrough,
                    ..Default::default()
                };
                editor.highlight_text_key(key, vec![range.clone()], highlight, false, cx);
                if span.style.has_custom_background() {
                    let background = span.style.background;
                    editor.highlight_background(
                        key,
                        &[range],
                        move |_, theme| convert_color(&background, theme),
                        cx,
                    );
                }
            }
            if at_end {
                editor.move_to_end(&MoveToEnd, window, cx);
            } else {
                let _was_scrolled = editor.set_scroll_position(scroll_position, window, cx);
            }
        });
        self.highlight_count = new_highlight_count;
        self.last_text = Some(extracted.text);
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
        self.highlight_count
    }

    #[cfg(test)]
    pub(crate) fn full_history_scan_count(&self) -> usize {
        self.full_history_scan_count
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
