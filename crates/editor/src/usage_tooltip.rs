use std::time::Duration;

use gpui::{Animation, AnimationExt, AnyElement, App, Context, Entity, SharedString, Window};
use ui::{Label, LabelSize, prelude::*, tooltip_container};

use crate::{Anchor, Editor};

pub(crate) struct UsageTooltip {
    anchor: Anchor,
    text: SharedString,
    fading: bool,
    generation: u64,
}

#[derive(Clone)]
pub(crate) struct UsageTooltipSnapshot {
    pub(crate) anchor: Anchor,
    pub(crate) text: SharedString,
    pub(crate) fading: bool,
    pub(crate) generation: u64,
}

impl Editor {
    /// Shows a short-lived hint at `anchor`. It fades out after three seconds,
    /// or immediately after the user clicks elsewhere in the window.
    pub fn show_usage_tooltip(
        &mut self,
        anchor: Anchor,
        text: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.usage_tooltip_generation = self.usage_tooltip_generation.wrapping_add(1);
        let generation = self.usage_tooltip_generation;
        self.usage_tooltip = Some(UsageTooltip {
            anchor,
            text,
            fading: false,
            generation,
        });

        cx.spawn_in(window, async move |editor, cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            editor
                .update(cx, |editor, cx| {
                    if editor
                        .usage_tooltip
                        .as_ref()
                        .is_some_and(|tooltip| tooltip.generation == generation && !tooltip.fading)
                    {
                        editor.begin_usage_tooltip_fade(cx);
                    }
                })
                .ok();
        })
        .detach();

        cx.notify();
    }

    pub(crate) fn usage_tooltip_snapshot(&self) -> Option<UsageTooltipSnapshot> {
        self.usage_tooltip
            .as_ref()
            .map(|tooltip| UsageTooltipSnapshot {
                anchor: tooltip.anchor,
                text: tooltip.text.clone(),
                fading: tooltip.fading,
                generation: tooltip.generation,
            })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn usage_tooltip_text(&self) -> Option<SharedString> {
        self.usage_tooltip
            .as_ref()
            .map(|tooltip| tooltip.text.clone())
    }

    pub(crate) fn dismiss_usage_tooltip(&mut self, cx: &mut Context<Self>) {
        self.begin_usage_tooltip_fade(cx);
    }

    fn begin_usage_tooltip_fade(&mut self, cx: &mut Context<Self>) {
        let Some(tooltip) = self.usage_tooltip.as_mut() else {
            return;
        };
        if tooltip.fading {
            return;
        }
        tooltip.fading = true;
        let generation = tooltip.generation;
        cx.spawn(async move |editor, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(500))
                .await;
            editor
                .update(cx, |editor, cx| {
                    if editor
                        .usage_tooltip
                        .as_ref()
                        .is_some_and(|tooltip| tooltip.generation == generation)
                    {
                        editor.clear_usage_tooltip(cx);
                    }
                })
                .ok();
        })
        .detach();
        cx.notify();
    }

    pub fn clear_usage_tooltip(&mut self, cx: &mut Context<Self>) {
        self.usage_tooltip = None;
        cx.notify();
    }
}

pub(crate) fn render_usage_tooltip(
    tooltip: &UsageTooltipSnapshot,
    editor: Entity<Editor>,
    cx: &mut App,
) -> AnyElement {
    let text = tooltip.text.clone();
    let element = div()
        .debug_selector(|| "usage-popup-tooltip".into())
        .on_mouse_down_out(move |_, _window, cx| {
            editor.update(cx, |editor, cx| editor.dismiss_usage_tooltip(cx));
        })
        .child(tooltip_container(cx, |el, _cx| {
            el.child(Label::new(text).size(LabelSize::Small))
        }));

    if tooltip.fading {
        element
            .with_animation(
                ("usage-tooltip-fade", tooltip.generation),
                Animation::new(Duration::from_millis(500)),
                |element, delta| element.opacity(1.0 - delta),
            )
            .into_any_element()
    } else {
        element.into_any_element()
    }
}
