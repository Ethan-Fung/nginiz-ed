use std::collections::HashSet;
use std::mem;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use editor::Editor;
use file_icons::FileIcons;
use gpui::{
    App, Context, Entity, EntityId, EventEmitter, FocusHandle, Focusable, Global, IntoElement,
    ParentElement, Render, RenderImage, SharedString, Styled, Subscription, Task, WeakEntity,
    Window, div, img,
};
use language::{Buffer, BufferEvent};
use multi_buffer::MultiBuffer;
use project::{Project, ProjectPath};
use settings::Settings as _;
use ui::prelude::*;
use util::ResultExt;
use workspace::item::{Item, SerializableItem};
use workspace::notifications::NotifyResultExt;
use workspace::{ItemId, Pane, SaveIntent, Workspace, WorkspaceId, delete_unloaded_items};

use crate::svg_preview_settings::SvgPreviewSettings;
use crate::{OpenFollowingPreview, OpenPreview, OpenPreviewToTheSide, ShowSource};

pub struct SvgPreviewView {
    focus_handle: FocusHandle,
    workspace: WeakEntity<Workspace>,
    buffer: Option<Entity<Buffer>>,
    current_svg: Option<Result<Arc<RenderImage>, SharedString>>,
    _refresh: Task<()>,
    _buffer_subscription: Option<Subscription>,
    _workspace_subscription: Option<Subscription>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SvgPreviewMode {
    /// The preview will always show the contents of the provided editor.
    Default,
    /// The preview will "follow" the last active editor of an SVG file.
    Follow,
}

#[derive(Default)]
struct SuppressedSvgAutoPreviews(HashSet<EntityId>);

impl Global for SuppressedSvgAutoPreviews {}

impl SvgPreviewView {
    pub fn new(
        mode: SvgPreviewMode,
        active_buffer: Entity<MultiBuffer>,
        workspace_handle: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        cx.new(|cx| {
            let workspace_subscription = if mode == SvgPreviewMode::Follow
                && let Some(workspace) = workspace_handle.upgrade()
            {
                Some(Self::subscribe_to_workspace(workspace, window, cx))
            } else {
                None
            };

            let buffer = active_buffer.read_with(cx, |buffer, _cx| buffer.as_singleton());

            let subscription = buffer
                .as_ref()
                .map(|buffer| Self::create_buffer_subscription(buffer, window, cx));

            let mut this = Self {
                focus_handle: cx.focus_handle(),
                workspace: workspace_handle,
                buffer,
                current_svg: None,
                _buffer_subscription: subscription,
                _workspace_subscription: workspace_subscription,
                _refresh: Task::ready(()),
            };
            this.render_image(window, cx);

            this
        })
    }

    fn subscribe_to_workspace(
        workspace: Entity<Workspace>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Subscription {
        cx.subscribe_in(
            &workspace,
            window,
            move |this: &mut SvgPreviewView, workspace, event: &workspace::Event, window, cx| {
                if let workspace::Event::ActiveItemChanged = event {
                    let workspace = workspace.read(cx);
                    if let Some(active_item) = workspace.active_item(cx)
                        && let Some(buffer) = active_item.downcast::<MultiBuffer>()
                        && Self::is_svg_file(&buffer, cx)
                    {
                        let Some(buffer) = buffer.read(cx).as_singleton() else {
                            return;
                        };
                        if this.buffer.as_ref() != Some(&buffer) {
                            this._buffer_subscription =
                                Some(Self::create_buffer_subscription(&buffer, window, cx));
                            this.buffer = Some(buffer);
                            this.render_image(window, cx);
                            cx.notify();
                        }
                    } else {
                        this.set_current(None, window, cx);
                    }
                }
            },
        )
    }

    fn render_image(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(buffer) = self.buffer.as_ref() else {
            return;
        };
        const SCALE_FACTOR: f32 = 1.0;

        let renderer = cx.svg_renderer();
        let content = buffer.read(cx).snapshot();
        let background_task = cx.background_spawn(async move {
            renderer.render_single_frame(content.text().as_bytes(), SCALE_FACTOR)
        });

        self._refresh = cx.spawn_in(window, async move |this, cx| {
            let result = background_task.await;

            this.update_in(cx, |view, window, cx| {
                let current = result.map_err(|e| e.to_string().into());
                view.set_current(Some(current), window, cx);
            })
            .ok();
        });
    }

    pub fn open_for_project_path(
        project_path: ProjectPath,
        workspace: &mut Workspace,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        let open_buffer = workspace
            .project()
            .update(cx, |project, cx| project.open_buffer(project_path, cx));

        cx.spawn_in(window, async move |workspace, cx| {
            let Some(buffer) = open_buffer
                .await
                .notify_workspace_async_err(workspace.clone(), cx)
            else {
                return;
            };

            workspace
                .update_in(cx, |workspace, window, cx| {
                    let buffer = cx.new(|cx| MultiBuffer::singleton(buffer, cx));
                    let pane = workspace.active_pane().clone();
                    Self::open_preview_in_pane(workspace, buffer, pane, window, cx);
                })
                .ok();
        })
        .detach();
    }

    fn set_current(
        &mut self,
        image: Option<Result<Arc<RenderImage>, SharedString>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(Ok(image)) = mem::replace(&mut self.current_svg, image) {
            window.drop_image(image).ok();
        }
        cx.notify();
    }

    fn find_existing_preview_item(
        pane: &Pane,
        buffer: &Entity<MultiBuffer>,
        cx: &App,
    ) -> Option<(Entity<SvgPreviewView>, usize)> {
        let buffer_id = buffer.read(cx).as_singleton()?.entity_id();
        let view = pane.items_of_type::<SvgPreviewView>().find(|view| {
            view.read(cx)
                .buffer
                .as_ref()
                .is_some_and(|existing| existing.entity_id() == buffer_id)
        })?;
        let index = pane.index_for_item(&view)?;
        Some((view, index))
    }

    pub fn resolve_active_item_as_svg_buffer(
        workspace: &Workspace,
        cx: &mut Context<Workspace>,
    ) -> Option<Entity<MultiBuffer>> {
        workspace
            .active_item(cx)?
            .act_as::<MultiBuffer>(cx)
            .filter(|buffer| Self::is_svg_file(&buffer, cx))
    }

    fn create_svg_view(
        mode: SvgPreviewMode,
        workspace: &mut Workspace,
        buffer: Entity<MultiBuffer>,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Entity<SvgPreviewView> {
        let workspace_handle = workspace.weak_handle();
        SvgPreviewView::new(mode, buffer, workspace_handle, window, cx)
    }

    fn create_buffer_subscription(
        buffer: &Entity<Buffer>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Subscription {
        cx.subscribe_in(
            buffer,
            window,
            move |this, _buffer, event: &BufferEvent, window, cx| match event {
                BufferEvent::Edited { .. } | BufferEvent::Saved => {
                    this.render_image(window, cx);
                }
                _ => {}
            },
        )
    }

    pub fn is_svg_path(path: &Path) -> bool {
        path.extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("svg"))
    }

    pub fn is_svg_file(buffer: &Entity<MultiBuffer>, cx: &App) -> bool {
        buffer
            .read(cx)
            .as_singleton()
            .and_then(|buffer| buffer.read(cx).file())
            .is_some_and(|file| Self::is_svg_path(Path::new(file.file_name(cx))))
    }

    pub fn project_path(&self, cx: &App) -> Option<ProjectPath> {
        let file = self.buffer.as_ref()?.read(cx).file()?;
        Some(ProjectPath::from_file(file.as_ref(), cx))
    }

    pub fn open_preview_in_pane(
        workspace: &mut Workspace,
        buffer: Entity<MultiBuffer>,
        pane: Entity<Pane>,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        Self::activate_or_add_preview(workspace, buffer, pane, true, true, window, cx);
    }

    pub fn open_preview_to_the_side_of_pane(
        workspace: &mut Workspace,
        buffer: Entity<MultiBuffer>,
        origin_pane: Entity<Pane>,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        let target_pane = workspace.adjacent_pane_of(&origin_pane, window, cx);
        Self::activate_or_add_preview(workspace, buffer, target_pane, false, false, window, cx);
    }

    fn activate_or_add_preview(
        workspace: &mut Workspace,
        buffer: Entity<MultiBuffer>,
        pane: Entity<Pane>,
        activate: bool,
        focus: bool,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Entity<SvgPreviewView> {
        let existing_view = Self::find_existing_preview_item(pane.read(cx), &buffer, cx);
        let view = if let Some((existing_view, existing_view_idx)) = existing_view {
            pane.update(cx, |pane, cx| {
                pane.activate_item(existing_view_idx, activate, focus, window, cx);
            });
            existing_view
        } else {
            let view =
                Self::create_svg_view(SvgPreviewMode::Default, workspace, buffer, window, cx);
            pane.update(cx, |pane, cx| {
                pane.add_item(Box::new(view.clone()), activate, focus, None, window, cx)
            });
            view
        };
        cx.notify();
        view
    }

    fn show_source(&mut self, _: &ShowSource, window: &mut Window, cx: &mut Context<Self>) {
        let preview_id = cx.entity_id();
        let Some(buffer) = self.buffer.clone() else {
            return;
        };
        let workspace_handle = self.workspace.clone();

        window.defer(cx, move |window, cx| {
            workspace_handle
                .update(cx, |workspace, cx| {
                    let Some(pane) = workspace.pane_for_item_id(preview_id) else {
                        return;
                    };
                    let project = workspace.project().clone();
                    let buffer_id = buffer.entity_id();
                    let existing_editor = workspace.items_of_type::<Editor>(cx).find(|editor| {
                        editor
                            .read(cx)
                            .buffer()
                            .read(cx)
                            .as_singleton()
                            .is_some_and(|editor_buffer| editor_buffer.entity_id() == buffer_id)
                    });

                    match existing_editor {
                        Some(editor) => {
                            workspace.activate_item(&editor, true, true, window, cx);
                        }
                        None => {
                            let editor = cx.new(|cx| {
                                Editor::for_buffer(buffer.clone(), Some(project), window, cx)
                            });
                            let editor_id = editor.entity_id();
                            cx.global_mut::<SuppressedSvgAutoPreviews>()
                                .0
                                .insert(editor_id);
                            App::observe_release(cx, &editor, move |_, cx| {
                                cx.global_mut::<SuppressedSvgAutoPreviews>()
                                    .0
                                    .remove(&editor_id);
                            })
                            .detach();
                            workspace.add_item(
                                pane.clone(),
                                Box::new(editor),
                                None,
                                true,
                                true,
                                window,
                                cx,
                            );
                        }
                    }

                    pane.update(cx, |pane, cx| {
                        pane.close_item_by_id(preview_id, SaveIntent::Skip, window, cx)
                    })
                    .detach_and_log_err(cx);
                })
                .log_err();
        });
    }

    pub fn register(workspace: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
        cx.default_global::<SuppressedSvgAutoPreviews>();

        let workspace_entity = cx.entity();
        cx.subscribe_in(
            &workspace_entity,
            window,
            |workspace, _, event: &workspace::Event, window, cx| {
                let workspace::Event::ItemAdded { item } = event else {
                    return;
                };
                if cx
                    .global::<SuppressedSvgAutoPreviews>()
                    .0
                    .contains(&item.item_id())
                {
                    return;
                }
                if !SvgPreviewSettings::get_global(cx).open_svg_files_in_preview
                    || workspace.is_restoring()
                {
                    return;
                }
                let Some(editor) = item.downcast::<Editor>() else {
                    return;
                };
                let buffer = editor.read(cx).buffer().clone();
                if !Self::is_svg_file(&buffer, cx) {
                    return;
                }
                let Some(pane) = workspace.pane_for_item_id(item.item_id()) else {
                    return;
                };
                let replaces_editor = !item.is_dirty(cx);
                let replaces_temporary_editor =
                    replaces_editor && pane.read(cx).is_active_preview_item(item.item_id());
                let activate = workspace.active_pane() == &pane
                    && pane
                        .read(cx)
                        .active_item()
                        .is_some_and(|active_item| active_item.item_id() == item.item_id());
                let focus = editor.focus_handle(cx).contains_focused(window, cx);
                let preview = Self::activate_or_add_preview(
                    workspace,
                    buffer,
                    pane.clone(),
                    activate,
                    focus,
                    window,
                    cx,
                );
                if !replaces_editor {
                    return;
                }
                pane.update(cx, |pane, cx| {
                    if replaces_temporary_editor {
                        pane.replace_preview_item_id(preview.entity_id(), window, cx);
                    } else {
                        pane.remove_item(item.item_id(), false, false, window, cx);
                    }
                });
            },
        )
        .detach();

        workspace.register_action(move |workspace, _: &OpenPreview, window, cx| {
            if let Some(item) = workspace.item_for_action(window, cx)
                && let Some(buffer) = item.act_as::<MultiBuffer>(cx)
                && Self::is_svg_file(&buffer, cx)
                && let Some(pane) = workspace.pane_for_item_id(item.item_id())
            {
                Self::open_preview_in_pane(workspace, buffer, pane, window, cx);
            }
        });

        workspace.register_action(move |workspace, _: &OpenPreviewToTheSide, window, cx| {
            if let Some(buffer) = Self::resolve_active_item_as_svg_buffer(workspace, cx) {
                let pane = workspace.active_pane().clone();
                Self::open_preview_to_the_side_of_pane(workspace, buffer, pane, window, cx);
            }
        });

        workspace.register_action(move |workspace, _: &OpenFollowingPreview, window, cx| {
            if let Some(editor) = Self::resolve_active_item_as_svg_buffer(workspace, cx)
                && Self::is_svg_file(&editor, cx)
            {
                let view =
                    Self::create_svg_view(SvgPreviewMode::Follow, workspace, editor, window, cx);
                workspace.active_pane().update(cx, |pane, cx| {
                    pane.add_item(Box::new(view), true, true, None, window, cx)
                });
                cx.notify();
            }
        });
    }
}

impl Render for SvgPreviewView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let background = SvgPreviewSettings::get_global(cx).background;
        v_flex()
            .id("SvgPreview")
            .key_context("SvgPreview")
            .track_focus(&self.focus_handle(cx))
            .on_action(cx.listener(Self::show_source))
            .size_full()
            .bg(cx.theme().colors().editor_background)
            .flex()
            .justify_center()
            .items_center()
            .map(|this| match self.current_svg.clone() {
                Some(Ok(image)) => this.child(div().bg(background).child(
                    img(image).max_w_full().max_h_full().with_fallback(|| {
                        h_flex()
                            .p_4()
                            .gap_2()
                            .child(Icon::new(IconName::Warning))
                            .child(i18n::tr!("Failed to load SVG image"))
                            .into_any_element()
                    }),
                )),
                Some(Err(e)) => this.child(div().p_4().child(e).into_any_element()),
                None => this.child(div().p_4().child(i18n::tr!("No SVG file selected"))),
            })
    }
}

impl Focusable for SvgPreviewView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl EventEmitter<()> for SvgPreviewView {}

impl Item for SvgPreviewView {
    type Event = ();

    fn tab_icon(&self, _window: &Window, cx: &App) -> Option<Icon> {
        self.buffer
            .as_ref()
            .and_then(|buffer| buffer.read(cx).file())
            .and_then(|file| FileIcons::get_icon(file.path().as_std_path(), cx))
            .map(Icon::from_path)
            .or_else(|| Some(Icon::new(IconName::Image)))
    }

    fn tab_content_text(&self, _detail: usize, cx: &App) -> SharedString {
        self.buffer
            .as_ref()
            .and_then(|svg_path| svg_path.read(cx).file())
            .map(|name| format!("Preview {}", name.file_name(cx)).into())
            .unwrap_or_else(|| "SVG Preview".into())
    }

    fn tab_extra_context_menu_actions(
        &self,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Vec<(SharedString, Box<dyn gpui::Action>)> {
        vec![(i18n::tr!("Show Source").into(), Box::new(ShowSource))]
    }

    fn telemetry_event_text(&self) -> Option<&'static str> {
        Some("svg preview: open")
    }

    fn to_item_events(_event: &Self::Event, _f: &mut dyn FnMut(workspace::item::ItemEvent)) {}
}

impl SerializableItem for SvgPreviewView {
    fn serialized_item_kind() -> &'static str {
        "SvgPreviewView"
    }

    fn deserialize(
        project: Entity<Project>,
        workspace: WeakEntity<Workspace>,
        workspace_id: WorkspaceId,
        item_id: ItemId,
        window: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Entity<Self>>> {
        let db = persistence::SvgPreviewDb::global(cx);
        window.spawn(cx, async move |cx| {
            let abs_path = db
                .get_preview(item_id, workspace_id)?
                .context("No SVG preview entry found")?;

            let (worktree, relative_path) = project
                .update(cx, |project, cx| {
                    project.find_or_create_worktree(abs_path, false, cx)
                })
                .await
                .context("Path not found")?;
            let worktree_id = worktree.read_with(cx, |worktree, _| worktree.id());

            let project_path = ProjectPath {
                worktree_id,
                path: relative_path,
            };

            let buffer = project
                .update(cx, |project, cx| project.open_buffer(project_path, cx))
                .await?;

            cx.update(|window, cx| {
                let buffer = cx.new(|cx| MultiBuffer::singleton(buffer, cx));
                SvgPreviewView::new(SvgPreviewMode::Default, buffer, workspace, window, cx)
            })
        })
    }

    fn cleanup(
        workspace_id: WorkspaceId,
        alive_items: Vec<ItemId>,
        _window: &mut Window,
        cx: &mut App,
    ) -> Task<Result<()>> {
        let db = persistence::SvgPreviewDb::global(cx);
        delete_unloaded_items(alive_items, workspace_id, "svg_previews", &db, cx)
    }

    fn serialize(
        &mut self,
        workspace: &mut Workspace,
        item_id: ItemId,
        _closing: bool,
        cx: &mut Context<Self>,
    ) -> Option<Task<Result<()>>> {
        let workspace_id = workspace.database_id()?;
        let buffer = self.buffer.as_ref()?;
        let file = buffer.read(cx).file()?;
        let worktree_id = file.worktree_id(cx);
        let abs_path = workspace
            .project()
            .read(cx)
            .worktree_for_id(worktree_id, cx)?
            .read(cx)
            .absolutize(file.path());
        let db = persistence::SvgPreviewDb::global(cx);
        Some(cx.background_spawn(async move {
            db.save_preview(item_id, workspace_id, abs_path).await
        }))
    }

    fn should_serialize(&self, _event: &Self::Event) -> bool {
        false
    }
}

mod persistence {
    use std::path::PathBuf;

    use db::{
        query,
        sqlez::{domain::Domain, thread_safe_connection::ThreadSafeConnection},
        sqlez_macros::sql,
    };
    use workspace::{ItemId, WorkspaceDb, WorkspaceId};

    pub struct SvgPreviewDb(ThreadSafeConnection);

    impl Domain for SvgPreviewDb {
        const NAME: &str = stringify!(SvgPreviewDb);

        const MIGRATIONS: &[&str] = &[sql!(
            CREATE TABLE svg_previews (
                workspace_id INTEGER,
                item_id INTEGER,
                abs_path BLOB,

                PRIMARY KEY(workspace_id, item_id),
                FOREIGN KEY(workspace_id) REFERENCES workspaces(workspace_id)
                ON DELETE CASCADE
            ) STRICT;
        )];
    }

    db::static_connection!(SvgPreviewDb, [WorkspaceDb]);

    impl SvgPreviewDb {
        query! {
            pub async fn save_preview(
                item_id: ItemId,
                workspace_id: WorkspaceId,
                abs_path: PathBuf
            ) -> Result<()> {
                INSERT OR REPLACE INTO svg_previews(item_id, workspace_id, abs_path)
                VALUES (?, ?, ?)
            }
        }

        query! {
            pub fn get_preview(item_id: ItemId, workspace_id: WorkspaceId) -> Result<Option<PathBuf>> {
                SELECT abs_path
                FROM svg_previews
                WHERE item_id = ? AND workspace_id = ?
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use editor::Editor;
    use fs::FakeFs;
    use gpui::{App, Entity, TestAppContext, UpdateGlobal as _, WindowHandle};
    use project::{Project, ProjectPath};
    use serde_json::json;
    use util::path;
    use util::rel_path::rel_path;
    use workspace::item::ItemHandle;
    use workspace::{AppState, MultiWorkspace, Workspace};

    use super::SvgPreviewView;
    use crate::ShowSource;

    fn init_test(cx: &mut TestAppContext) {
        cx.update(|cx| {
            cx.set_global(db::AppDatabase::test_new());
            AppState::test(cx);
            editor::init(cx);
            crate::init(cx);
        });
    }

    async fn svg_workspace(
        cx: &mut TestAppContext,
        files: serde_json::Value,
    ) -> (
        Entity<Project>,
        Entity<Workspace>,
        WindowHandle<MultiWorkspace>,
    ) {
        init_test(cx);
        let fs = FakeFs::new(cx.executor());
        fs.insert_tree(path!("/project"), files).await;
        let project = Project::test(fs, [path!("/project").as_ref()], cx).await;
        let multi_workspace =
            cx.add_window(|window, cx| MultiWorkspace::test_new(project.clone(), window, cx));
        let workspace = multi_workspace
            .update(cx, |multi_workspace, _, _| {
                multi_workspace.workspace().clone()
            })
            .unwrap();
        (project, workspace, multi_workspace)
    }

    async fn open_project_file(
        cx: &mut TestAppContext,
        project: &Entity<Project>,
        multi_workspace: &WindowHandle<MultiWorkspace>,
        path: &str,
    ) -> Box<dyn ItemHandle> {
        let open = multi_workspace
            .update(cx, |multi_workspace, window, cx| {
                multi_workspace.workspace().update(cx, |workspace, cx| {
                    workspace.open_path(
                        test_project_path(project, path, cx),
                        None,
                        true,
                        window,
                        cx,
                    )
                })
            })
            .unwrap();
        let item = open.await.unwrap();
        cx.run_until_parked();
        item
    }

    fn test_project_path(project: &Entity<Project>, path: &str, cx: &App) -> ProjectPath {
        let worktree_id = project.read(cx).worktrees(cx).next().unwrap().read(cx).id();
        ProjectPath {
            worktree_id,
            path: rel_path(path).into(),
        }
    }

    fn set_auto_preview_enabled(cx: &mut App, enabled: bool) {
        settings::SettingsStore::update_global(cx, |store, cx| {
            store.update_user_settings(cx, |settings| {
                settings
                    .svg_preview
                    .get_or_insert_default()
                    .open_svg_files_in_preview = Some(enabled);
            });
        });
    }

    fn svg_source() -> serde_json::Value {
        json!({
            "icon.svg": "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"8\" height=\"8\"></svg>"
        })
    }

    #[gpui::test]
    async fn auto_preview_replaces_editor_when_enabled(cx: &mut TestAppContext) {
        let (project, workspace, multi_workspace) = svg_workspace(cx, svg_source()).await;
        cx.update(|cx| set_auto_preview_enabled(cx, true));

        let editor_item = open_project_file(cx, &project, &multi_workspace, "icon.svg").await;

        cx.update(|cx| {
            assert!(
                workspace.read(cx).active_item_as::<SvgPreviewView>(cx).is_some(),
                "the active item should be the SVG preview"
            );
            assert!(
                workspace
                    .read(cx)
                    .panes()
                    .iter()
                    .all(|pane| pane.read(cx).index_for_item(editor_item.as_ref()).is_none()),
                "the source editor tab should be replaced by the preview"
            );
        });
    }

    #[gpui::test]
    async fn auto_preview_disabled_keeps_editor(cx: &mut TestAppContext) {
        let (project, workspace, multi_workspace) = svg_workspace(cx, svg_source()).await;
        cx.update(|cx| set_auto_preview_enabled(cx, false));

        open_project_file(cx, &project, &multi_workspace, "icon.svg").await;

        cx.update(|cx| {
            assert!(
                workspace.read(cx).active_item_as::<Editor>(cx).is_some(),
                "the SVG file should stay in the text editor when the setting is off"
            );
            assert_eq!(
                workspace.read(cx).items_of_type::<SvgPreviewView>(cx).count(),
                0
            );
        });
    }

    #[gpui::test]
    async fn show_source_reopens_editor_without_loop(cx: &mut TestAppContext) {
        let (project, workspace, multi_workspace) = svg_workspace(cx, svg_source()).await;
        cx.update(|cx| set_auto_preview_enabled(cx, true));

        open_project_file(cx, &project, &multi_workspace, "icon.svg").await;
        cx.update(|cx| {
            assert!(
                workspace.read(cx).active_item_as::<SvgPreviewView>(cx).is_some(),
                "the SVG file should open in the preview first"
            );
        });

        multi_workspace
            .update(cx, |_, window, cx| {
                window.dispatch_action(Box::new(ShowSource), cx);
            })
            .unwrap();
        cx.run_until_parked();
        cx.run_until_parked();

        cx.update(|cx| {
            assert!(
                workspace.read(cx).active_item_as::<Editor>(cx).is_some(),
                "Show Source should return to the text editor"
            );
            assert_eq!(
                workspace.read(cx).items_of_type::<SvgPreviewView>(cx).count(),
                0,
                "the preview tab should be closed"
            );
        });

        cx.run_until_parked();
        cx.update(|cx| {
            assert!(
                workspace.read(cx).active_item_as::<Editor>(cx).is_some(),
                "returning to the source must not be replaced by the automatic preview again"
            );
        });
    }
}
