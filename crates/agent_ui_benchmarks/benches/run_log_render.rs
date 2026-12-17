use std::time::Duration;

use gpui::{AppContext as _, BenchAppContext};
use settings::SettingsStore;
use terminal::{
    TerminalBuilder,
    terminal_settings::{AlternateScroll, CursorShape},
};
use util::paths::PathStyle;

#[allow(dead_code)]
#[path = "../../run_ui/src/log_view.rs"]
mod log_view;

const MAX_SCROLL_HISTORY_LINES: usize = 100_000;
const LOG_RECORD_WIDTH: usize = 78;
const TERMINAL_RECORD_WIDTH: usize = LOG_RECORD_WIDTH + 2;

#[gpui::bench(
    inputs = log_sizes(),
    input_name = "target_bytes",
    group = "RunLogView idle redraw",
    fps = 120,
    sample_size = 10
)]
fn run_log_idle_redraw(target_bytes: &usize, cx: &mut BenchAppContext) {
    init_context(cx);

    let (log_text, last_line, record_count) = make_log(*target_bytes);
    let terminal = cx.update(|cx| {
        let builder = TerminalBuilder::new_display_only(
            CursorShape::default(),
            AlternateScroll::On,
            Some(MAX_SCROLL_HISTORY_LINES),
            0,
            cx.background_executor(),
            PathStyle::local(),
        );
        cx.new(|cx| builder.subscribe(cx))
    });
    cx.update(|cx| {
        terminal.update(cx, |terminal, cx| {
            terminal.write_output(log_text.as_bytes(), cx);
        });
    });
    cx.run_until(|| {
        cx.read(|cx| {
            terminal
                .read_with(cx, |terminal, _| terminal.get_content())
                .contains(&last_line)
                .then_some(())
        })
    });

    let terminal_line_count =
        cx.read(|cx| terminal.read_with(cx, |terminal, _| terminal.total_lines()));
    assert!(
        terminal_line_count <= MAX_SCROLL_HISTORY_LINES,
        "the fixture must remain within terminal scrollback"
    );
    assert!(record_count > 0, "the fixture must contain output records");

    let mut window = cx.add_empty_window();
    let run_log_view = window.update(|window, cx| {
        window.replace_root(cx, |window, cx| {
            log_view::RunLogView::new(terminal.clone(), true, window, cx)
        })
    });
    cx.run_until_idle();

    cx.bench_renderer(run_log_view, |_, _, cx| cx.notify());

    let terminal_content =
        cx.read(|cx| terminal.read_with(cx, |terminal, _| terminal.get_content()));
    assert!(
        terminal_content.contains(&last_line),
        "repeated idle redraws must retain the final log record"
    );
}

fn log_sizes() -> Vec<usize> {
    [512 * 1024, 2 * 1024 * 1024, 4 * 1024 * 1024].to_vec()
}

fn make_log(target_bytes: usize) -> (String, String, usize) {
    let record_count = target_bytes / TERMINAL_RECORD_WIDTH;
    let mut log_text = String::with_capacity(record_count * TERMINAL_RECORD_WIDTH);
    let mut last_line = String::new();

    for index in 0..record_count {
        last_line = format!("log-record-{index:08} ");
        last_line.push_str(&"x".repeat(LOG_RECORD_WIDTH - last_line.len()));
        log_text.push_str(&last_line);
        log_text.push_str("\r\n");
    }

    (log_text, last_line, record_count)
}

fn init_context(cx: &mut BenchAppContext) {
    cx.update(|cx| {
        let default_settings = settings::default_settings();
        let settings = SettingsStore::new(cx, &default_settings);
        cx.set_global(settings);
        assets::Assets.load_test_fonts(cx);
        theme_settings::init(theme::LoadThemes::JustBase, cx);
        editor::init(cx);
    });
}

gpui::bench_group! {
    name = benches;
    config = criterion::Criterion::default()
        .warm_up_time(Duration::from_millis(200))
        .measurement_time(Duration::from_millis(600));
    targets = run_log_idle_redraw
}

gpui::bench_main!(benches);
