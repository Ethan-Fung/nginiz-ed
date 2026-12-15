use collab_ui::collab_panel;
use i18n::tr;
use gpui::{App, Menu, MenuItem, OsAction};
use project::DisableAiSettings;
use release_channel::ReleaseChannel;
use settings::Settings;
use terminal_view::terminal_panel;
use zed_actions::{Quit, assistant, debug_panel, dev, git_panel, project_panel};

pub fn app_menus(cx: &mut App) -> Vec<Menu> {
    let mut view_items = vec![
        MenuItem::action(
            tr!("Zoom In"),
            zed_actions::IncreaseBufferFontSize { persist: false },
        ),
        MenuItem::action(
            tr!("Zoom Out"),
            zed_actions::DecreaseBufferFontSize { persist: false },
        ),
        MenuItem::action(
            tr!("Reset Zoom"),
            zed_actions::ResetBufferFontSize { persist: false },
        ),
        MenuItem::action(
            tr!("Reset All Zoom"),
            zed_actions::ResetAllZoom { persist: false },
        ),
        MenuItem::separator(),
        MenuItem::action(tr!("Toggle Left Dock"), workspace::ToggleLeftDock),
        MenuItem::action(tr!("Toggle Right Dock"), workspace::ToggleRightDock),
        MenuItem::action(tr!("Toggle Bottom Dock"), workspace::ToggleBottomDock),
        MenuItem::action(tr!("Toggle All Docks"), workspace::ToggleAllDocks),
        MenuItem::submenu(Menu {
            name: tr!("Editor Layout"),
            disabled: false,
            items: vec![
                MenuItem::action(tr!("Split Up"), workspace::SplitUp::default()),
                MenuItem::action(tr!("Split Down"), workspace::SplitDown::default()),
                MenuItem::action(tr!("Split Left"), workspace::SplitLeft::default()),
                MenuItem::action(tr!("Split Right"), workspace::SplitRight::default()),
            ],
        }),
        MenuItem::separator(),
        MenuItem::action(tr!("Project Panel"), project_panel::ToggleFocus),
        MenuItem::action(tr!("Outline Panel"), outline_panel::ToggleFocus),
        MenuItem::action(tr!("Collab Panel"), collab_panel::ToggleFocus),
        MenuItem::action(tr!("Terminal Panel"), terminal_panel::Toggle),
        MenuItem::action(tr!("Debugger Panel"), debug_panel::ToggleFocus),
    ];

    if !DisableAiSettings::get_global(cx).disable_ai {
        view_items.push(MenuItem::action(tr!("Agent Panel"), assistant::ToggleFocus));
    }

    view_items.extend([
        MenuItem::action(tr!("Git Panel"), git_panel::ToggleFocus),
        MenuItem::separator(),
        MenuItem::action(tr!("Diagnostics"), diagnostics::Deploy),
        MenuItem::separator(),
    ]);

    if ReleaseChannel::try_global(cx) == Some(ReleaseChannel::Dev) {
        view_items.push(MenuItem::action(
            tr!("Toggle GPUI Inspector"),
            dev::ToggleInspector,
        ));
        view_items.push(MenuItem::separator());
    }

    vec![
        Menu {
            name: tr!("Nginized"),
            disabled: false,
            items: vec![
                MenuItem::action(tr!("About Nginized"), zed_actions::About),
                MenuItem::action(tr!("Check for Updates"), auto_update::Check),
                MenuItem::action(tr!("Use Development Update Channel"), auto_update::UseDevChannel),
                MenuItem::action(tr!("Use Stable Update Channel"), auto_update::UseStableChannel),
                MenuItem::separator(),
                MenuItem::submenu(Menu::new(tr!("Settings")).items([
                    MenuItem::action(tr!("Open Settings"), zed_actions::OpenSettings),
                    MenuItem::action(tr!("Open Settings File"), super::OpenSettingsFile),
                    MenuItem::action(tr!("Open Project Settings"), zed_actions::OpenProjectSettings),
                    MenuItem::action(tr!("Open Project Settings File"), super::OpenProjectSettingsFile),
                    MenuItem::action(tr!("Open Default Settings"), super::OpenDefaultSettings),
                    MenuItem::separator(),
                    MenuItem::action(tr!("Open Keymap"), zed_actions::OpenKeymap),
                    MenuItem::action(tr!("Open Keymap File"), zed_actions::OpenKeymapFile),
                    MenuItem::action(tr!("Open Default Key Bindings"), zed_actions::OpenDefaultKeymap),
                    MenuItem::separator(),
                    MenuItem::action(
                        tr!("Select Theme..."),
                        zed_actions::theme_selector::Toggle::default(),
                    ),
                    MenuItem::action(
                        tr!("Select Icon Theme..."),
                        zed_actions::icon_theme_selector::Toggle::default(),
                    ),
                ])),
                MenuItem::separator(),
                #[cfg(target_os = "macos")]
                MenuItem::os_submenu(tr!("Services"), gpui::SystemMenuType::Services),
                MenuItem::separator(),
                MenuItem::action(tr!("Extensions"), zed_actions::Extensions::default()),
                #[cfg(not(target_os = "windows"))]
                MenuItem::action(tr!("Install CLI"), install_cli::InstallCliBinary),
                MenuItem::separator(),
                #[cfg(target_os = "macos")]
                MenuItem::action(tr!("Hide Nginized"), super::Hide),
                #[cfg(target_os = "macos")]
                MenuItem::action(tr!("Hide Others"), super::HideOthers),
                #[cfg(target_os = "macos")]
                MenuItem::action(tr!("Show All"), super::ShowAll),
                MenuItem::separator(),
                MenuItem::action(tr!("Quit Nginized"), Quit),
            ],
        },
        Menu {
            name: tr!("File"),
            disabled: false,
            items: vec![
                MenuItem::action(tr!("New"), workspace::NewFile),
                MenuItem::action(tr!("New Window"), workspace::NewWindow),
                MenuItem::separator(),
                #[cfg(not(target_os = "macos"))]
                MenuItem::action(tr!("Open File..."), workspace::OpenFiles),
                MenuItem::action(
                    if cfg!(not(target_os = "macos")) {
                        tr!("Open Folder...")
                    } else {
                        tr!("Open…")
                    },
                    workspace::Open::default(),
                ),
                MenuItem::action(tr!("Open Recent…"), zed_actions::OpenRecent::default()),
                MenuItem::action(tr!("Open Remote…"), zed_actions::OpenRemote::default()),
                MenuItem::separator(),
                MenuItem::action(tr!("Add Folder to Project…"), workspace::AddFolderToProject),
                MenuItem::separator(),
                MenuItem::action(tr!("Save"), workspace::Save { save_intent: None }),
                MenuItem::action(tr!("Save As…"), workspace::SaveAs),
                MenuItem::action(tr!("Save All"), workspace::SaveAll { save_intent: None }),
                MenuItem::separator(),
                MenuItem::action(
                    tr!("Close Editor"),
                    workspace::CloseActiveItem {
                        save_intent: None,
                        close_pinned: true,
                    },
                ),
                MenuItem::action(tr!("Close Project"), workspace::CloseProject),
                MenuItem::action(tr!("Close Window"), workspace::CloseWindow),
            ],
        },
        Menu {
            name: tr!("Edit"),
            disabled: false,
            items: vec![
                MenuItem::os_action(tr!("Undo"), editor::actions::Undo, OsAction::Undo),
                MenuItem::os_action(tr!("Redo"), editor::actions::Redo, OsAction::Redo),
                MenuItem::separator(),
                MenuItem::os_action(tr!("Cut"), editor::actions::Cut, OsAction::Cut),
                MenuItem::os_action(tr!("Copy"), editor::actions::Copy, OsAction::Copy),
                MenuItem::action(tr!("Copy and Trim"), editor::actions::CopyAndTrim),
                MenuItem::os_action(tr!("Paste"), editor::actions::Paste, OsAction::Paste),
                MenuItem::separator(),
                MenuItem::action(tr!("Find"), search::buffer_search::Deploy::find()),
                MenuItem::action(tr!("Find in Project"), workspace::DeploySearch::default()),
                MenuItem::separator(),
                MenuItem::action(
                    tr!("Toggle Line Comment"),
                    editor::actions::ToggleComments::default(),
                ),
            ],
        },
        Menu {
            name: tr!("Selection"),
            disabled: false,
            items: vec![
                MenuItem::os_action(
                    tr!("Select All"),
                    editor::actions::SelectAll,
                    OsAction::SelectAll,
                ),
                MenuItem::action(tr!("Expand Selection"), editor::actions::SelectLargerSyntaxNode),
                MenuItem::action(tr!("Shrink Selection"), editor::actions::SelectSmallerSyntaxNode),
                MenuItem::action(tr!("Select Next Sibling"), editor::actions::SelectNextSyntaxNode),
                MenuItem::action(
                    tr!("Select Previous Sibling"),
                    editor::actions::SelectPreviousSyntaxNode,
                ),
                MenuItem::separator(),
                MenuItem::action(
                    tr!("Add Cursor Above"),
                    editor::actions::AddSelectionAbove {
                        skip_soft_wrap: true,
                    },
                ),
                MenuItem::action(
                    tr!("Add Cursor Below"),
                    editor::actions::AddSelectionBelow {
                        skip_soft_wrap: true,
                    },
                ),
                MenuItem::action(
                    tr!("Select Next Occurrence"),
                    editor::actions::SelectNext {
                        replace_newest: false,
                    },
                ),
                MenuItem::action(
                    tr!("Select Previous Occurrence"),
                    editor::actions::SelectPrevious {
                        replace_newest: false,
                    },
                ),
                MenuItem::action(tr!("Select All Occurrences"), editor::actions::SelectAllMatches),
                MenuItem::separator(),
                MenuItem::action(tr!("Move Line Up"), editor::actions::MoveLineUp),
                MenuItem::action(tr!("Move Line Down"), editor::actions::MoveLineDown),
                MenuItem::action(tr!("Duplicate Selection"), editor::actions::DuplicateLineDown),
            ],
        },
        Menu {
            name: tr!("View"),
            disabled: false,
            items: view_items,
        },
        Menu {
            name: tr!("Go"),
            disabled: false,
            items: vec![
                MenuItem::action(tr!("Back"), workspace::GoBack),
                MenuItem::action(tr!("Forward"), workspace::GoForward),
                MenuItem::separator(),
                MenuItem::action(tr!("Command Palette..."), zed_actions::command_palette::Toggle),
                MenuItem::separator(),
                MenuItem::action(tr!("Go to File..."), workspace::ToggleFileFinder::default()),
                // MenuItem::action(tr!("Go to Symbol in Project"), project_symbols::Toggle),
                MenuItem::action(
                    tr!("Go to Symbol in Editor..."),
                    zed_actions::outline::ToggleOutline,
                ),
                MenuItem::action(tr!("Go to Line/Column..."), editor::actions::ToggleGoToLine),
                MenuItem::separator(),
                MenuItem::action(
                    tr!("Go to Definition"),
                    editor::actions::GoToDefinition::default(),
                ),
                MenuItem::action(
                    tr!("Go to Declaration"),
                    editor::actions::GoToDeclaration::default(),
                ),
                MenuItem::action(
                    tr!("Go to Type Definition"),
                    editor::actions::GoToTypeDefinition::default(),
                ),
                MenuItem::action(
                    tr!("Find All References"),
                    editor::actions::FindAllReferences::default(),
                ),
                MenuItem::action(tr!("Show Incoming Calls"), call_hierarchy::ShowIncomingCalls),
                MenuItem::action(tr!("Show Outgoing Calls"), call_hierarchy::ShowOutgoingCalls),
                MenuItem::separator(),
                MenuItem::action(tr!("Next Problem"), editor::actions::GoToDiagnostic::default()),
                MenuItem::action(
                    tr!("Previous Problem"),
                    editor::actions::GoToPreviousDiagnostic::default(),
                ),
            ],
        },
        Menu {
            name: tr!("Run"),
            disabled: false,
            items: vec![
                MenuItem::action(
                    tr!("Spawn Task"),
                    zed_actions::Spawn::ViaModal {
                        reveal_target: None,
                    },
                ),
                MenuItem::action(tr!("Start Debugger"), debugger_ui::Start),
                MenuItem::separator(),
                MenuItem::action(tr!("Edit tasks.json…"), zed_actions::OpenProjectTasks),
                MenuItem::action(tr!("Edit debug.json…"), zed_actions::OpenProjectDebugTasks),
                MenuItem::separator(),
                MenuItem::action(tr!("Continue"), debugger_ui::Continue),
                MenuItem::action(tr!("Step Over"), debugger_ui::StepOver),
                MenuItem::action(tr!("Step Into"), debugger_ui::StepInto),
                MenuItem::action(tr!("Step Out"), debugger_ui::StepOut),
                MenuItem::separator(),
                MenuItem::action(tr!("Toggle Breakpoint"), editor::actions::ToggleBreakpoint),
                MenuItem::action(tr!("Edit Breakpoint"), editor::actions::EditLogBreakpoint),
                MenuItem::action(tr!("Clear All Breakpoints"), debugger_ui::ClearAllBreakpoints),
            ],
        },
        Menu {
            name: tr!("Window"),
            disabled: false,
            items: vec![
                MenuItem::action(tr!("Minimize"), super::Minimize),
                MenuItem::action(tr!("Zoom"), super::Zoom),
                MenuItem::separator(),
            ],
        },
        Menu {
            name: tr!("Help"),
            disabled: false,
            items: vec![
                MenuItem::action(
                    tr!("View Release Notes Locally"),
                    auto_update_ui::ViewReleaseNotesLocally,
                ),
                MenuItem::action(tr!("View Telemetry"), zed_actions::OpenTelemetryLog),
                MenuItem::action(tr!("View Dependency Licenses"), zed_actions::OpenLicenses),
                MenuItem::action(tr!("Show Welcome"), onboarding::ShowWelcome),
                MenuItem::separator(),
                MenuItem::action(tr!("File Bug Report..."), zed_actions::feedback::FileBugReport),
                MenuItem::action(tr!("Request Feature..."), zed_actions::feedback::RequestFeature),
                MenuItem::action(tr!("Email Us..."), zed_actions::feedback::EmailZed),
                MenuItem::separator(),
                MenuItem::action(
                    tr!("Documentation"),
                    super::OpenBrowser {
                        url: "https://zed.dev/docs".into(),
                    },
                ),
                MenuItem::action(tr!("Zed Repository"), feedback::OpenZedRepo),
                MenuItem::action(
                    tr!("Zed Twitter"),
                    super::OpenBrowser {
                        url: "https://twitter.com/zeddotdev".into(),
                    },
                ),
                MenuItem::action(
                    tr!("Join the Team"),
                    super::OpenBrowser {
                        url: "https://zed.dev/jobs".into(),
                    },
                ),
            ],
        },
    ]
}
