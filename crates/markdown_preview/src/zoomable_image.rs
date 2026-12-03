use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, CursorStyle, Hsla, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Pixels, Point, RenderOnce, ScrollDelta, ScrollEvent, SharedString, Size, Styled,
    Window, canvas, div, point, px, size,
};
use ui::prelude::*;

const MIN_ZOOM: f32 = 0.1;
const MAX_ZOOM: f32 = 20.0;
const SCROLL_LINE_MULTIPLIER: f32 = 20.0;
const DRAG_THRESHOLD: f32 = 3.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ImageZoomState {
    pub zoom: f32,
    pub pan: Point<Pixels>,
    pub base_size: Option<Size<Pixels>>,
}

impl Default for ImageZoomState {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            pan: Point::default(),
            base_size: None,
        }
    }
}

impl ImageZoomState {
    pub(crate) fn reset(&mut self) {
        self.zoom = 1.0;
        self.pan = Point::default();
    }
}

pub(crate) type ImageZoomStates = Rc<RefCell<HashMap<usize, ImageZoomState>>>;

#[derive(IntoElement)]
pub(crate) struct ZoomableImage {
    pub key: usize,
    pub state: ImageZoomState,
    pub background: Option<Hsla>,
    pub child: AnyElement,
    pub states: ImageZoomStates,
    pub on_notify: Rc<dyn Fn(&mut App)>,
    pub link_url: Option<SharedString>,
    pub on_link_click: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
}

impl RenderOnce for ZoomableImage {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let Self {
            key,
            state,
            background,
            child,
            states,
            on_notify,
            link_url,
            on_link_click,
        } = self;

        let bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
        let last_position = Rc::new(Cell::new(None::<Point<Pixels>>));
        let dragged = Rc::new(Cell::new(false));
        let is_scaled = state.zoom != 1.0 || state.pan != Point::default();
        let can_pan = state.zoom > 1.0;

        let viewport = if is_scaled {
            let base = state.base_size.unwrap_or_else(|| size(px(0.), px(0.)));
            let content_width = base.width * state.zoom;
            let content_height = base.height * state.zoom;
            div()
                .relative()
                .overflow_hidden()
                .w(base.width)
                .h(base.height)
                .child(
                    div()
                        .absolute()
                        .left(state.pan.x)
                        .top(state.pan.y)
                        .w(content_width)
                        .h(content_height)
                        .when_some(background, |this, color| this.bg(color))
                        .child(child),
                )
        } else {
            div()
                .relative()
                .self_start()
                .min_w_0()
                .when_some(background, |this, color| this.bg(color))
                .child(child)
        };

        let cursor = if can_pan {
            CursorStyle::OpenHand
        } else if link_url.is_some() {
            CursorStyle::PointingHand
        } else {
            CursorStyle::Arrow
        };

        let scroll_states = states.clone();
        let scroll_notify = on_notify.clone();
        let scroll_bounds = bounds.clone();
        let mouse_down_states = states.clone();
        let mouse_down_notify = on_notify.clone();
        let mouse_down_position = last_position.clone();
        let mouse_down_dragged = dragged.clone();
        let mouse_move_states = states.clone();
        let mouse_move_notify = on_notify.clone();
        let mouse_move_position = last_position.clone();
        let mouse_move_dragged = dragged.clone();
        let mouse_up_position = last_position;
        let mouse_up_dragged = dragged;
        let mouse_up_link = on_link_click.clone();
        let canvas_bounds = bounds;
        let canvas_states = states;

        viewport
            .cursor(cursor)
            .when(can_pan, |this| this.occlude())
            .on_scroll(move |event: &ScrollEvent, _window, cx| {
                if !(event.modifiers.control || event.modifiers.platform) {
                    return;
                }

                let Some(bounds) = scroll_bounds.get() else {
                    return;
                };
                let delta = match event.delta {
                    ScrollDelta::Pixels(pixels) => pixels.y.as_f32(),
                    ScrollDelta::Lines(lines) => lines.y * SCROLL_LINE_MULTIPLIER,
                };
                if delta == 0.0 {
                    cx.stop_propagation();
                    return;
                }

                let mut state_map = scroll_states.borrow_mut();
                let Some(state) = state_map.get_mut(&key) else {
                    return;
                };
                let Some(base) = state.base_size else {
                    return;
                };

                let old_zoom = state.zoom;
                let factor = if delta > 0.0 {
                    1.0 + delta.abs() * 0.01
                } else {
                    1.0 / (1.0 + delta.abs() * 0.01)
                };
                let new_zoom = (old_zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
                if new_zoom == old_zoom {
                    cx.stop_propagation();
                    return;
                }

                let relative = point(
                    event.position.x - bounds.origin.x - bounds.size.width / 2.0,
                    event.position.y - bounds.origin.y - bounds.size.height / 2.0,
                );
                let offset = point(relative.x - state.pan.x, relative.y - state.pan.y);
                state.pan = point(
                    state.pan.x + offset.x * (1.0 - new_zoom / old_zoom),
                    state.pan.y + offset.y * (1.0 - new_zoom / old_zoom),
                );
                state.zoom = new_zoom;
                clamp_pan(state, base);
                drop(state_map);

                scroll_notify(cx);
                cx.stop_propagation();
            })
            .on_mouse_down(MouseButton::Left, move |event, _window, cx| {
                if !can_pan {
                    return;
                }

                if event.click_count >= 2 {
                    let mut state_map = mouse_down_states.borrow_mut();
                    if let Some(state) = state_map.get_mut(&key) {
                        state.reset();
                    }
                    drop(state_map);
                    mouse_down_notify(cx);
                    cx.stop_propagation();
                    return;
                }

                mouse_down_position.set(Some(event.position));
                mouse_down_dragged.set(false);
                cx.stop_propagation();
            })
            .on_mouse_move(move |event, _window, cx| {
                let Some(last_position) = mouse_move_position.get() else {
                    return;
                };
                if !event.dragging() {
                    return;
                }

                let delta = point(
                    event.position.x - last_position.x,
                    event.position.y - last_position.y,
                );
                if !mouse_move_dragged.get()
                    && (delta.x.as_f32().abs() > DRAG_THRESHOLD
                        || delta.y.as_f32().abs() > DRAG_THRESHOLD)
                {
                    mouse_move_dragged.set(true);
                }

                mouse_move_position.set(Some(event.position));
                if !mouse_move_dragged.get() {
                    return;
                }

                let mut state_map = mouse_move_states.borrow_mut();
                let Some(state) = state_map.get_mut(&key) else {
                    return;
                };
                let Some(base) = state.base_size else {
                    return;
                };
                state.pan = point(state.pan.x + delta.x, state.pan.y + delta.y);
                clamp_pan(state, base);
                drop(state_map);

                mouse_move_notify(cx);
                cx.stop_propagation();
            })
            .on_mouse_up(MouseButton::Left, move |_event, window, cx| {
                if mouse_up_position.take().is_none() {
                    return;
                }

                let was_dragged = mouse_up_dragged.replace(false);
                cx.stop_propagation();

                if !was_dragged && let Some(link_click) = mouse_up_link.as_ref() {
                    link_click(window, cx);
                }
            })
            .child(
                canvas(
                    move |bounds, _window, _cx| {
                        canvas_bounds.set(Some(bounds));
                        if !is_scaled {
                            let mut state_map = canvas_states.borrow_mut();
                            let state = state_map.entry(key).or_default();
                            if state.base_size != Some(bounds.size) {
                                state.base_size = Some(bounds.size);
                                state.reset();
                            }
                        }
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

fn clamp_pan(state: &mut ImageZoomState, base: Size<Pixels>) {
    let content_width = base.width * state.zoom;
    let content_height = base.height * state.zoom;
    state.pan.x = clamp_axis(state.pan.x, base.width, content_width);
    state.pan.y = clamp_axis(state.pan.y, base.height, content_height);
}

fn clamp_axis(offset: Pixels, viewport: Pixels, content: Pixels) -> Pixels {
    if content <= viewport {
        (viewport - content) / 2.0
    } else {
        let minimum = viewport - content;
        px(f32::from(offset).clamp(f32::from(minimum), 0.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_axis_keeps_content_edges_at_viewport_edges() {
        assert_eq!(clamp_axis(px(50.0), px(200.0), px(400.0)), px(0.0));
        assert_eq!(clamp_axis(px(-500.0), px(200.0), px(400.0)), px(-200.0));
        assert_eq!(clamp_axis(px(10.0), px(200.0), px(100.0)), px(50.0));
    }
}

#[cfg(test)]
mod interaction_tests {
    use std::cell::Cell;
    use std::sync::Arc;

    use gpui::{
        App, Context, ImageSource, Modifiers, ParentElement, Render, RenderImage, ScrollDelta,
        ScrollEvent, ScrollSource, Styled, TestAppContext, TouchPhase, VisualTestContext, Window,
        div, img, point, px, size,
    };
    use util::ResultExt;

    use super::*;

    struct ZoomTestView {
        states: ImageZoomStates,
        link_clicks: Rc<Cell<usize>>,
    }

    impl Render for ZoomTestView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let states = self.states.clone();
            let link_clicks = self.link_clicks.clone();
            let state = states.borrow().get(&7).copied().unwrap_or_default();

            div().size(px(100.)).child(ZoomableImage {
                key: 7,
                state,
                background: None,
                child: div().size(px(100.)).into_any_element(),
                states,
                on_notify: Rc::new(|_cx: &mut App| {}),
                link_url: Some("link".into()),
                on_link_click: Some(Rc::new(move |_window, _cx| {
                    link_clicks.set(link_clicks.get() + 1);
                })),
            })
        }
    }

    fn add_zoom_view(
        zoom: f32,
        cx: &mut TestAppContext,
    ) -> (Rc<Cell<usize>>, ImageZoomStates, &mut VisualTestContext) {
        let states: ImageZoomStates = Rc::new(RefCell::new(HashMap::default()));
        states.borrow_mut().insert(
            7,
            ImageZoomState {
                zoom,
                pan: Point::default(),
                base_size: Some(size(px(100.), px(100.))),
            },
        );
        let link_clicks = Rc::new(Cell::new(0));
        let (_, cx) = cx.add_window_view(|_, _| ZoomTestView {
            states: states.clone(),
            link_clicks: link_clicks.clone(),
        });
        cx.run_until_parked();
        (link_clicks, states, cx)
    }

    #[gpui::test]
    fn ctrl_wheel_zooms_the_image(cx: &mut TestAppContext) {
        let (_, states, cx) = add_zoom_view(1.0, cx);

        cx.simulate_event(ScrollEvent {
            position: point(px(50.), px(50.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(10.))),
            modifiers: Modifiers {
                control: true,
                ..Default::default()
            },
            touch_phase: TouchPhase::Moved,
            source: ScrollSource::Pointer,
        });

        let state = states.borrow().get(&7).copied().expect("image state");
        assert!(state.zoom > 1.0, "control+wheel should zoom in");
    }

    #[gpui::test]
    fn clicking_a_zoomed_link_image_invokes_the_link_callback(cx: &mut TestAppContext) {
        let (link_clicks, _, cx) = add_zoom_view(2.0, cx);

        cx.simulate_click(point(px(50.), px(50.)), Modifiers::default());
        cx.run_until_parked();

        assert_eq!(link_clicks.get(), 1);
    }

    struct ZoomLayoutView {
        states: ImageZoomStates,
        wide_image: Arc<RenderImage>,
    }

    impl Render for ZoomLayoutView {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let states = self.states.clone();
            let state = states.borrow().get(&7).copied().unwrap_or_default();
            let wide_image = self.wide_image.clone();
            let view_handle = cx.entity().downgrade();

            div()
                .w(px(600.))
                .debug_selector(|| "zoom-layout-container".to_string())
                .flex()
                .flex_row()
                .flex_wrap()
                .items_start()
                .child(ZoomableImage {
                    key: 7,
                    state,
                    background: None,
                    child: div()
                        .min_w_0()
                        .debug_selector(|| "zoom-layout-image".to_string())
                        .child(
                            img(ImageSource::Render(wide_image))
                                .max_w_full()
                                .mr_1()
                                .mb_1(),
                        )
                        .into_any_element(),
                    states,
                    on_notify: Rc::new(move |cx: &mut App| {
                        view_handle.update(cx, |_view, cx| cx.notify()).log_err();
                    }),
                    link_url: None,
                    on_link_click: None,
                })
        }
    }

    fn add_zoom_layout_view(cx: &mut TestAppContext) -> (&mut VisualTestContext, ImageZoomStates) {
        let wide_image = cx.update(|cx| {
            cx.svg_renderer()
                .render_single_frame(
                    br#"<svg xmlns="http://www.w3.org/2000/svg" width="2000" height="10"></svg>"#,
                    1.0,
                )
                .expect("test svg should render")
        });
        let states: ImageZoomStates = Rc::new(RefCell::new(HashMap::default()));
        let (_, cx) = cx.add_window_view(|_, _| ZoomLayoutView {
            states: states.clone(),
            wide_image,
        });
        cx.run_until_parked();
        (cx, states)
    }

    #[gpui::test]
    fn wide_images_fit_the_preview_width_and_stay_centered_when_zoomed_out(
        cx: &mut TestAppContext,
    ) {
        let (cx, states) = add_zoom_layout_view(cx);

        let image = cx
            .debug_bounds("zoom-layout-image")
            .expect("image should be rendered");
        let container = cx
            .debug_bounds("zoom-layout-container")
            .expect("container should be rendered");
        assert!(
            image.size.width <= container.size.width,
            "wide image should fit the preview width: image {image:?}, container {container:?}"
        );
        assert!(
            image.size.height < px(10.),
            "wide image should be scaled down proportionally: image {image:?}"
        );

        let base_size = states
            .borrow()
            .get(&7)
            .and_then(|state| state.base_size)
            .expect("image base size should be captured");
        assert_eq!(
            base_size.width,
            px(600.),
            "image base width should be the preview width"
        );

        for _ in 0..6 {
            cx.simulate_event(ScrollEvent {
                position: point(px(50.), px(1.)),
                delta: ScrollDelta::Pixels(point(px(0.), px(-10.))),
                modifiers: Modifiers {
                    control: true,
                    ..Default::default()
                },
                touch_phase: TouchPhase::Moved,
                source: ScrollSource::Pointer,
            });
            cx.run_until_parked();
        }

        let image = cx
            .debug_bounds("zoom-layout-image")
            .expect("zoomed image should be rendered");
        let container = cx
            .debug_bounds("zoom-layout-container")
            .expect("container should be rendered");
        assert!(
            image.left() >= container.left() && image.right() <= container.right(),
            "zoomed-out image should remain within the preview: image {image:?}, container {container:?}"
        );
    }
}
