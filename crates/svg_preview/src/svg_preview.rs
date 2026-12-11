use gpui::{App, actions};
use workspace::Workspace;

pub mod svg_preview_settings;
pub mod svg_preview_view;

pub use zed_actions::preview::svg::{OpenPreview, OpenPreviewToTheSide};

use crate::svg_preview_view::SvgPreviewView;

actions!(
    svg,
    [
        /// Opens a following SVG preview that syncs with the editor.
        OpenFollowingPreview,
        /// Closes the SVG preview and returns focus to the source editor.
        ShowSource
    ]
);

pub fn init(cx: &mut App) {
    workspace::register_serializable_item::<SvgPreviewView>(cx);

    cx.observe_new(|workspace: &mut Workspace, window, cx| {
        let Some(window) = window else {
            return;
        };
        crate::svg_preview_view::SvgPreviewView::register(workspace, window, cx);
    })
    .detach();
}
