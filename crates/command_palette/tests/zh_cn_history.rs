use std::sync::Arc;
use std::time::Duration;

use command_palette::{CommandPalette, init};
use editor::Editor;
use gpui::{
    Focusable as _, Modifiers, MouseButton, TestAppContext, VisualContext as _, VisualTestContext,
    point, px,
};
use project::Project;
use settings::KeymapFile;
use workspace::{AppState, MultiWorkspace};
use zed_actions::command_palette::Toggle;

fn init_test(cx: &mut TestAppContext) -> Arc<AppState> {
    cx.update(|cx| {
        let app_state = AppState::test(cx);
        theme_settings::init(theme::LoadThemes::JustBase, cx);
        editor::init(cx);
        menu::init();
        workspace::init(app_state.clone(), cx);
        init(cx);
        cx.bind_keys(KeymapFile::load_panic_on_failure(
            r#"[{ "bindings": { "enter": "menu::Confirm" } }]"#,
            cx,
        ));
        app_state
    })
}

fn history_button_bounds(cx: &mut VisualTestContext) -> Option<gpui::Bounds<gpui::Pixels>> {
    cx.debug_bounds("command-history-0")
}

#[gpui::test]
async fn mouse_history_delete_removes_persisted_command_key_in_chinese_locale(
    cx: &mut TestAppContext,
) {
    let outcome = i18n::init("zh-CN");
    assert!(
        matches!(
            outcome,
            i18n::InitOutcome::Applied(i18n::Locale::ZhCn)
                | i18n::InitOutcome::AlreadyInitialized(i18n::Locale::ZhCn)
        ),
        "unexpected i18n init outcome: {outcome:?}"
    );
    assert_eq!(
        i18n::translate_action_label("editor: backspace").as_ref(),
        "编辑器：退格"
    );

    let app_state = init_test(cx);
    let project = Project::test(app_state.fs.clone(), [], cx).await;
    let (multi_workspace, cx) =
        cx.add_window_view(|window, cx| MultiWorkspace::test_new(project.clone(), window, cx));
    let workspace =
        multi_workspace.read_with(cx, |multi_workspace, _| multi_workspace.workspace().clone());

    let editor = cx.new_window_entity(|window, cx| {
        let mut editor = Editor::single_line(window, cx);
        editor.set_text("abc", window, cx);
        editor
    });
    workspace.update_in(cx, |workspace, window, cx| {
        workspace.add_item_to_active_pane(Box::new(editor.clone()), None, true, window, cx);
        editor.update(cx, |editor, cx| window.focus(&editor.focus_handle(cx), cx))
    });

    cx.dispatch_action(Toggle);
    cx.run_until_parked();
    cx.simulate_input("bcksp");
    cx.run_until_parked();
    cx.dispatch_action(menu::Confirm);
    cx.run_until_parked();
    workspace.read_with(cx, |_, cx| {
        assert_eq!(editor.read(cx).text(cx), "ab");
    });

    cx.dispatch_action(Toggle);
    cx.run_until_parked();
    let history_button = history_button_bounds(cx)
        .expect("translated command should have a command-history delete button");
    let center = history_button.center();
    // Non-delete gestures must keep the palette open and the history entry
    // intact: right-click, then press on the delete button and drag away.
    cx.simulate_mouse_move(center, None, Modifiers::default());
    cx.simulate_mouse_down(center, MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_up(center, MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_down(center, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(
        center - point(px(100.0), px(0.0)),
        MouseButton::Left,
        Modifiers::default(),
    );
    cx.simulate_mouse_up(
        center - point(px(100.0), px(0.0)),
        MouseButton::Left,
        Modifiers::default(),
    );
    workspace.read_with(cx, |_, cx| {
        assert_eq!(editor.read(cx).text(cx), "ab");
    });
    assert!(
        workspace.read_with(cx, |workspace, cx| {
            workspace.active_modal::<CommandPalette>(cx).is_some()
        }),
        "right-click and drag-away gestures should not dismiss the palette"
    );
    assert!(
        history_button_bounds(cx).is_some(),
        "non-delete gestures should leave the command-history delete button visible"
    );

    cx.simulate_mouse_move(center, None, Modifiers::default());
    cx.simulate_click(center, Modifiers::default());
    for _ in 0..50 {
        cx.run_until_parked();
        if history_button_bounds(cx).is_none() {
            break;
        }
        cx.background_executor
            .timer(Duration::from_millis(10))
            .await;
    }

    assert!(
        workspace.read_with(cx, |workspace, cx| {
            workspace.active_modal::<CommandPalette>(cx).is_some()
        }),
        "clicking the delete button should not close the palette"
    );
    assert!(
        history_button_bounds(cx).is_none(),
        "mouse delete should remove the persisted `editor: backspace` history entry, not the Chinese display name"
    );
}
