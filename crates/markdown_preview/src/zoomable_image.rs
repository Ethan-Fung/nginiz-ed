use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    AnyElement, App, CursorStyle, DispatchPhase, Hsla, InteractiveElement, IntoElement,
    MouseButton, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point, RenderOnce,
    ScrollDelta, ScrollEvent, SharedString, Size, Styled, Window, canvas, div, point, px, size,
};
use ui::prelude::*;

const MIN_ZOOM: f32 = 0.1;
const MAX_ZOOM: f32 = 20.0;
const SCROLL_PIXELS_PER_LINE: f32 = 20.0;
const ZOOM_STEP_PER_LINE: f32 = 1.05;
const DRAG_THRESHOLD: f32 = 3.0;

#[derive(Clone, Copy, Debug, PartialEq)]
struct DragState {
    origin: Point<Pixels>,
    last_position: Point<Pixels>,
    moved: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ImageZoomState {
    pub zoom: f32,
    pub pan: Point<Pixels>,
    pub base_size: Option<Size<Pixels>>,
    drag: Option<DragState>,
}

impl Default for ImageZoomState {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            pan: Point::default(),
            base_size: None,
            drag: None,
        }
    }
}

impl ImageZoomState {
    pub(crate) fn reset(&mut self) {
        self.zoom = 1.0;
        self.pan = Point::default();
        self.drag = None;
    }

    fn start_drag(&mut self, position: Point<Pixels>) {
        self.drag = Some(DragState {
            origin: position,
            last_position: position,
            moved: false,
        });
    }

    fn drag_to(&mut self, position: Point<Pixels>) -> Option<Point<Pixels>> {
        let drag = self.drag.as_mut()?;
        if !drag.moved {
            if (position.x - drag.origin.x).as_f32().abs() <= DRAG_THRESHOLD
                && (position.y - drag.origin.y).as_f32().abs() <= DRAG_THRESHOLD
            {
                return None;
            }
            drag.moved = true;
            let delta = point(position.x - drag.origin.x, position.y - drag.origin.y);
            drag.last_position = position;
            return Some(delta);
        }

        let delta = point(
            position.x - drag.last_position.x,
            position.y - drag.last_position.y,
        );
        drag.last_position = position;
        Some(delta)
    }

    fn finish_drag(&mut self) -> Option<bool> {
        self.drag.take().map(|drag| drag.moved)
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
                        .debug_selector(|| "zoomable-image-content".to_string())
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
        let mouse_down_states = states.clone();
        let mouse_down_notify = on_notify.clone();
        let drag_notify = on_notify.clone();
        let drag_link = on_link_click.clone();
        let canvas_prepaint_states = states.clone();
        let canvas_states = states;

        viewport
            .cursor(cursor)
            .when(can_pan, |this| this.block_mouse_except_scroll())
            .on_scroll(move |event: &ScrollEvent, _window, cx| {
                if !(event.modifiers.control || event.modifiers.platform) {
                    return;
                }

                let delta_lines = match event.delta {
                    ScrollDelta::Pixels(pixels) => pixels.y.as_f32() / SCROLL_PIXELS_PER_LINE,
                    ScrollDelta::Lines(lines) => lines.y,
                };
                if delta_lines == 0.0 {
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
                let new_zoom =
                    (old_zoom * ZOOM_STEP_PER_LINE.powf(delta_lines)).clamp(MIN_ZOOM, MAX_ZOOM);
                if new_zoom == old_zoom {
                    cx.stop_propagation();
                    return;
                }

                let center = point(base.width / 2.0, base.height / 2.0);
                let ratio = new_zoom / old_zoom;
                state.pan = point(
                    center.x - (center.x - state.pan.x) * ratio,
                    center.y - (center.y - state.pan.y) * ratio,
                );
                state.zoom = new_zoom;
                state.drag = None;
                clamp_pan(state, base);
                drop(state_map);

                scroll_notify(cx);
                cx.stop_propagation();
            })
            .on_mouse_down(MouseButton::Left, move |event, _window, cx| {
                if event.click_count >= 2 {
                    let mut state_map = mouse_down_states.borrow_mut();
                    let Some(state) = state_map.get_mut(&key) else {
                        return;
                    };
                    if state.zoom == 1.0 && state.pan == Point::default() {
                        return;
                    }
                    state.reset();
                    drop(state_map);
                    mouse_down_notify(cx);
                    cx.stop_propagation();
                    return;
                }

                if !can_pan {
                    return;
                }

                let mut state_map = mouse_down_states.borrow_mut();
                if let Some(state) = state_map.get_mut(&key) {
                    state.start_drag(event.position);
                }
                drop(state_map);
                cx.stop_propagation();
            })
            .child(
                canvas(
                    move |bounds, _window, _cx| {
                        if !is_scaled {
                            let mut state_map = canvas_prepaint_states.borrow_mut();
                            let state = state_map.entry(key).or_default();
                            if state.base_size != Some(bounds.size) {
                                state.base_size = Some(bounds.size);
                                state.reset();
                            }
                        }
                    },
                    move |viewport_bounds, _, window, _cx| {
                        let move_states = canvas_states.clone();
                        let move_notify = drag_notify.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _window, cx| {
                            if phase != DispatchPhase::Bubble {
                                return;
                            }

                            let mut state_map = move_states.borrow_mut();
                            let Some(state) = state_map.get_mut(&key) else {
                                return;
                            };
                            if state.drag.is_none() {
                                return;
                            }
                            if event.pressed_button != Some(MouseButton::Left) {
                                state.finish_drag();
                                return;
                            }
                            let Some(base) = state.base_size else {
                                return;
                            };
                            let Some(delta) = state.drag_to(event.position) else {
                                return;
                            };
                            state.pan = point(state.pan.x + delta.x, state.pan.y + delta.y);
                            clamp_pan(state, base);
                            drop(state_map);

                            move_notify(cx);
                            cx.stop_propagation();
                        });

                        let up_states = canvas_states;
                        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                            if phase != DispatchPhase::Bubble || event.button != MouseButton::Left {
                                return;
                            }
                            let moved = up_states
                                .borrow_mut()
                                .get_mut(&key)
                                .and_then(ImageZoomState::finish_drag);
                            let Some(moved) = moved else {
                                return;
                            };
                            cx.stop_propagation();

                            if !moved
                                && viewport_bounds.contains(&event.position)
                                && let Some(link_click) = drag_link.as_ref()
                            {
                                link_click(window, cx);
                            }
                        });
                    },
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
        App, Context, Entity, ImageSource, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent,
        MouseUpEvent, ParentElement, Render, RenderImage, ScrollDelta, ScrollEvent, ScrollHandle,
        ScrollSource, StatefulInteractiveElement, Styled, TestAppContext, TouchPhase,
        VisualTestContext, Window, div, img, point, px, size,
    };
    use markdown::{Markdown, MarkdownElement, MarkdownOptions, MarkdownStyle};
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
                ..Default::default()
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

    struct ScrollableZoomView {
        states: ImageZoomStates,
        scroll_handle: ScrollHandle,
    }

    impl Render for ScrollableZoomView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let states = self.states.clone();
            let state = states.borrow().get(&7).copied().unwrap_or_default();
            div()
                .id("scrollable-zoom-test-container")
                .size(px(300.))
                .overflow_y_scroll()
                .track_scroll(&self.scroll_handle)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(div().h(px(800.)).child(ZoomableImage {
                            key: 7,
                            state,
                            background: None,
                            child: div().size(px(200.)).into_any_element(),
                            states,
                            on_notify: Rc::new(|_cx: &mut App| {}),
                            link_url: None,
                            on_link_click: None,
                        }))
                        .child(div().h(px(800.))),
                )
        }
    }

    #[gpui::test]
    fn plain_wheel_over_zoomed_image_scrolls_the_outer_container(cx: &mut TestAppContext) {
        let states: ImageZoomStates = Rc::new(RefCell::new(HashMap::default()));
        states.borrow_mut().insert(
            7,
            ImageZoomState {
                zoom: 2.0,
                pan: Point::default(),
                base_size: Some(size(px(200.), px(200.))),
                ..Default::default()
            },
        );
        let scroll_handle = ScrollHandle::new();
        let (_, cx) = cx.add_window_view(|_, _| ScrollableZoomView {
            states: states.clone(),
            scroll_handle: scroll_handle.clone(),
        });
        cx.run_until_parked();

        let before = scroll_handle.offset();
        cx.simulate_event(ScrollEvent {
            position: point(px(50.), px(50.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(-120.))),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
            source: ScrollSource::Pointer,
        });
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(200));
        cx.run_until_parked();

        let state = states.borrow().get(&7).copied().expect("image state");
        assert_eq!(state.zoom, 2.0, "plain wheel must not zoom the image");
        let after = scroll_handle.offset();
        assert!(
            after.y < before.y,
            "plain wheel over a zoomed image should scroll the outer preview: before {before:?}, after {after:?}"
        );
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

    struct ZoomInteractionView {
        states: ImageZoomStates,
    }

    impl Render for ZoomInteractionView {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let states = self.states.clone();
            let state = states.borrow().get(&7).copied().unwrap_or_default();
            let view_handle = cx.entity().downgrade();

            div().size(px(100.)).child(ZoomableImage {
                key: 7,
                state,
                background: None,
                child: div().size(px(100.)).into_any_element(),
                states,
                on_notify: Rc::new(move |cx: &mut App| {
                    view_handle.update(cx, |_view, cx| cx.notify()).log_err();
                }),
                link_url: None,
                on_link_click: None,
            })
        }
    }

    fn add_interaction_view(
        zoom: f32,
        cx: &mut TestAppContext,
    ) -> (&mut VisualTestContext, ImageZoomStates) {
        let states: ImageZoomStates = Rc::new(RefCell::new(HashMap::default()));
        states.borrow_mut().insert(
            7,
            ImageZoomState {
                zoom,
                pan: Point::default(),
                base_size: Some(size(px(100.), px(100.))),
                ..Default::default()
            },
        );
        let (_, cx) = cx.add_window_view(|_, _| ZoomInteractionView {
            states: states.clone(),
        });
        cx.run_until_parked();
        (cx, states)
    }

    fn control_wheel(delta: ScrollDelta, position: Point<Pixels>) -> ScrollEvent {
        ScrollEvent {
            position,
            delta,
            modifiers: Modifiers {
                control: true,
                ..Default::default()
            },
            touch_phase: TouchPhase::Moved,
            source: ScrollSource::Pointer,
        }
    }

    #[gpui::test]
    fn zoom_centers_on_the_image(cx: &mut TestAppContext) {
        let (cx, states) = add_interaction_view(1.0, cx);

        cx.simulate_event(control_wheel(
            ScrollDelta::Lines(point(0.0, 3.0)),
            point(px(10.), px(10.)),
        ));

        let state = states.borrow().get(&7).copied().expect("image state");
        assert!(state.zoom > 1.0, "control+wheel should zoom in");
        let expected_pan = px(50.0) * (1.0 - state.zoom);
        assert!(
            (state.pan.x - expected_pan).abs() <= px(1.0)
                && (state.pan.y - expected_pan).abs() <= px(1.0),
            "zoom should stay centered on the image: pan {:?}, zoom {}",
            state.pan,
            state.zoom
        );
    }

    #[gpui::test]
    fn zoom_drag_pans_the_image(cx: &mut TestAppContext) {
        let (cx, states) = add_interaction_view(2.0, cx);

        cx.simulate_event(MouseDownEvent {
            position: point(px(50.), px(50.)),
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        });
        for x in [px(40.), px(30.)] {
            cx.simulate_event(MouseMoveEvent {
                position: point(x, px(50.)),
                pressed_button: Some(MouseButton::Left),
                modifiers: Modifiers::default(),
            });
            cx.run_until_parked();
        }
        cx.simulate_event(MouseUpEvent {
            position: point(px(30.), px(50.)),
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
            click_count: 1,
        });

        let state = states.borrow().get(&7).copied().expect("image state");
        assert_eq!(
            state.pan.x,
            px(-20.0),
            "dragging after zooming should pan the image"
        );
    }

    #[gpui::test]
    fn zoom_drag_continues_outside_the_viewport_and_ends_on_release(cx: &mut TestAppContext) {
        let (cx, states) = add_interaction_view(2.0, cx);
        states.borrow_mut().get_mut(&7).expect("image state").pan = point(px(-50.), px(-50.));

        cx.simulate_event(MouseDownEvent {
            position: point(px(50.), px(50.)),
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        });
        for position in [point(px(160.), px(50.)), point(px(160.), px(80.))] {
            cx.simulate_event(MouseMoveEvent {
                position,
                pressed_button: Some(MouseButton::Left),
                modifiers: Modifiers::default(),
            });
            cx.run_until_parked();
        }

        {
            let state_map = states.borrow();
            let state = state_map.get(&7).expect("image state");
            assert_eq!(
                state.pan,
                point(px(0.), px(-20.)),
                "dragging outside the viewport must keep panning the image"
            );
            assert!(
                state.drag.is_some(),
                "the drag should stay active until the button is released"
            );
        }

        cx.simulate_event(MouseUpEvent {
            position: point(px(160.), px(80.)),
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
            click_count: 1,
        });
        cx.run_until_parked();
        {
            let state_map = states.borrow();
            let state = state_map.get(&7).expect("image state");
            assert!(
                state.drag.is_none(),
                "releasing outside the viewport must finish the drag"
            );
        }

        let pan_after_release = states.borrow().get(&7).expect("image state").pan;
        cx.simulate_event(MouseDownEvent {
            position: point(px(160.), px(160.)),
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        });
        cx.simulate_event(MouseMoveEvent {
            position: point(px(180.), px(170.)),
            pressed_button: Some(MouseButton::Left),
            modifiers: Modifiers::default(),
        });
        cx.simulate_event(MouseUpEvent {
            position: point(px(180.), px(170.)),
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
            click_count: 1,
        });
        cx.run_until_parked();
        let state = states.borrow().get(&7).copied().expect("image state");
        assert_eq!(
            state.pan, pan_after_release,
            "a later drag elsewhere must not move the image after releasing outside"
        );
        assert!(state.drag.is_none());
    }

    #[gpui::test]
    fn zoom_drag_ends_when_the_pressed_button_is_lost(cx: &mut TestAppContext) {
        let (cx, states) = add_interaction_view(2.0, cx);
        states.borrow_mut().get_mut(&7).expect("image state").pan = point(px(-50.), px(-50.));

        cx.simulate_event(MouseDownEvent {
            position: point(px(50.), px(50.)),
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        });
        cx.simulate_event(MouseMoveEvent {
            position: point(px(60.), px(60.)),
            pressed_button: Some(MouseButton::Left),
            modifiers: Modifiers::default(),
        });
        cx.run_until_parked();
        assert_eq!(
            states.borrow().get(&7).expect("image state").pan,
            point(px(-40.), px(-40.))
        );

        cx.simulate_event(MouseMoveEvent {
            position: point(px(80.), px(80.)),
            pressed_button: None,
            modifiers: Modifiers::default(),
        });
        cx.run_until_parked();
        {
            let state_map = states.borrow();
            let state = state_map.get(&7).expect("image state");
            assert!(
                state.drag.is_none(),
                "a move without a pressed button must end the drag"
            );
            assert_eq!(state.pan, point(px(-40.), px(-40.)));
        }

        cx.simulate_event(MouseMoveEvent {
            position: point(px(90.), px(90.)),
            pressed_button: Some(MouseButton::Left),
            modifiers: Modifiers::default(),
        });
        cx.run_until_parked();
        assert_eq!(
            states.borrow().get(&7).expect("image state").pan,
            point(px(-40.), px(-40.)),
            "later pointer movement must not resume a drag whose button state was lost"
        );
    }

    #[gpui::test]
    fn double_click_resets_zoomed_out_images(cx: &mut TestAppContext) {
        for zoom in [0.5, 0.1] {
            let (visual_cx, states) = add_interaction_view(zoom, cx);
            visual_cx.simulate_event(MouseDownEvent {
                position: point(px(50.), px(50.)),
                button: MouseButton::Left,
                modifiers: Modifiers::default(),
                click_count: 2,
                first_mouse: false,
            });
            visual_cx.simulate_event(MouseUpEvent {
                position: point(px(50.), px(50.)),
                button: MouseButton::Left,
                modifiers: Modifiers::default(),
                click_count: 2,
            });
            visual_cx.run_until_parked();

            let state = states.borrow().get(&7).copied().expect("image state");
            assert_eq!(
                state.zoom, 1.0,
                "double click should reset a {zoom}x image to 100%"
            );
            assert_eq!(state.pan, Point::default());
            assert!(state.drag.is_none());
        }
    }

    #[gpui::test]
    fn double_click_resets_an_offset_image_at_default_zoom(cx: &mut TestAppContext) {
        let (cx, states) = add_interaction_view(1.0, cx);
        states.borrow_mut().get_mut(&7).expect("image state").pan = point(px(-10.), px(-5.));
        states.borrow_mut().get_mut(&7).expect("image state").zoom = 1.0;

        cx.simulate_event(MouseDownEvent {
            position: point(px(50.), px(50.)),
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
            click_count: 2,
            first_mouse: false,
        });
        cx.run_until_parked();

        let state = states.borrow().get(&7).copied().expect("image state");
        assert_eq!(state.zoom, 1.0);
        assert_eq!(
            state.pan,
            Point::default(),
            "an offset image should reset even when its zoom is already 100%"
        );
    }

    #[gpui::test]
    fn zoom_wheel_step_is_smooth(cx: &mut TestAppContext) {
        let (cx, states) = add_interaction_view(1.0, cx);

        cx.simulate_event(control_wheel(
            ScrollDelta::Lines(point(0.0, 3.0)),
            point(px(50.), px(50.)),
        ));

        let state = states.borrow().get(&7).copied().expect("image state");
        assert!(
            state.zoom > 1.05 && state.zoom < 1.2,
            "one wheel notch should zoom by a small step, got {}",
            state.zoom
        );
    }

    struct HighZoomMarkdownView {
        markdown: Entity<Markdown>,
        states: ImageZoomStates,
        image: Arc<RenderImage>,
        background: Option<Hsla>,
    }

    impl Render for HighZoomMarkdownView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let states = self.states.clone();
            let scale_states = states.clone();
            let image = self.image.clone();
            let background = self.background;

            div().w(px(600.)).child(
                MarkdownElement::new(self.markdown.clone(), MarkdownStyle::default())
                    .image_resolver(move |_, _| Some(ImageSource::Render(image.clone())))
                    .image_wrapper(move |context, child| {
                        let state = states
                            .borrow()
                            .get(&context.source_offset)
                            .copied()
                            .unwrap_or_default();
                        ZoomableImage {
                            key: context.source_offset,
                            state,
                            background,
                            child,
                            states: states.clone(),
                            on_notify: Rc::new(|_cx: &mut App| {}),
                            link_url: None,
                            on_link_click: None,
                        }
                        .into_any_element()
                    })
                    .image_scale(move |source_offset| {
                        scale_states
                            .borrow()
                            .get(&source_offset)
                            .map(|state| state.zoom)
                            .unwrap_or(1.0)
                    }),
            )
        }
    }

    #[gpui::test]
    fn zoom_high_level_keeps_image_scaled(cx: &mut TestAppContext) {
        cx.update(|cx| {
            if !cx.has_global::<settings::SettingsStore>() {
                settings::init(cx);
            }
            if !cx.has_global::<theme::GlobalTheme>() {
                theme_settings::init(theme::LoadThemes::JustBase, cx);
            }
        });

        let image = cx.update(|cx| {
            cx.svg_renderer()
                .render_single_frame(
                    br#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"></svg>"#,
                    1.0,
                )
                .expect("test svg should render")
        });
        let states: ImageZoomStates = Rc::new(RefCell::new(HashMap::default()));
        states.borrow_mut().insert(
            0,
            ImageZoomState {
                zoom: 4.0,
                pan: point(px(-900.), px(-900.)),
                base_size: Some(size(px(600.), px(600.))),
                ..Default::default()
            },
        );

        let (_, cx) = cx.add_window_view(|_, cx| HighZoomMarkdownView {
            markdown: cx.new(|cx| Markdown::new("![](diagram.svg)".into(), None, None, cx)),
            states: states.clone(),
            image,
            background: None,
        });
        cx.run_until_parked();

        let image = cx
            .debug_bounds("markdown_image_0")
            .expect("image should be rendered");
        assert!(
            image.size.height > px(1000.),
            "image should grow with the zoomed content: image {image:?}"
        );
    }

    #[gpui::test]
    fn wrapped_images_keep_their_intrinsic_width_at_default_zoom(cx: &mut TestAppContext) {
        cx.update(|cx| {
            if !cx.has_global::<settings::SettingsStore>() {
                settings::init(cx);
            }
            if !cx.has_global::<theme::GlobalTheme>() {
                theme_settings::init(theme::LoadThemes::JustBase, cx);
            }
        });

        let image = cx.update(|cx| {
            cx.svg_renderer()
                .render_single_frame(
                    br#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"></svg>"#,
                    1.0,
                )
                .expect("test svg should render")
        });
        let states: ImageZoomStates = Rc::new(RefCell::new(HashMap::default()));
        states.borrow_mut().insert(0, ImageZoomState::default());

        let (_, cx) = cx.add_window_view(|_, cx| HighZoomMarkdownView {
            markdown: cx.new(|cx| Markdown::new("![](diagram.svg)".into(), None, None, cx)),
            states: states.clone(),
            image,
            background: None,
        });
        cx.run_until_parked();

        let image = cx
            .debug_bounds("markdown_image_0")
            .expect("image should be rendered");
        assert!(
            image.size.width < px(200.),
            "a small wrapped image should not stretch to the preview width: image {image:?}"
        );
    }

    fn add_html_markdown_zoom_view<'a>(
        source: &'static str,
        image: Arc<RenderImage>,
        cx: &'a mut TestAppContext,
    ) -> (
        Entity<HighZoomMarkdownView>,
        ImageZoomStates,
        &'a mut VisualTestContext,
    ) {
        cx.update(|cx| {
            if !cx.has_global::<settings::SettingsStore>() {
                settings::init(cx);
            }
            if !cx.has_global::<theme::GlobalTheme>() {
                theme_settings::init(theme::LoadThemes::JustBase, cx);
            }
        });
        let states: ImageZoomStates = Rc::new(RefCell::new(HashMap::default()));
        let (view, cx) = cx.add_window_view(|_, cx| HighZoomMarkdownView {
            markdown: cx.new(|cx| {
                Markdown::new_with_options(
                    source.into(),
                    None,
                    None,
                    MarkdownOptions {
                        parse_html: true,
                        ..Default::default()
                    },
                    cx,
                )
            }),
            states: states.clone(),
            image,
            background: Some(gpui::white()),
        });
        cx.run_until_parked();
        (view, states, cx)
    }

    #[gpui::test]
    fn html_images_with_explicit_pixel_dimensions_scale_with_zoom(cx: &mut TestAppContext) {
        let image = cx.update(|cx| {
            cx.svg_renderer()
                .render_single_frame(
                    br#"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100"></svg>"#,
                    1.0,
                )
                .expect("test svg should render")
        });

        for (source, case) in [
            (r#"<img src="diagram.svg" width="240">"#, "width only"),
            (r#"<img src="diagram.svg" height="120">"#, "height only"),
            (
                r#"<img src="diagram.svg" width="240" height="120">"#,
                "width and height",
            ),
        ] {
            let (view, states, cx) = add_html_markdown_zoom_view(source, image.clone(), cx);
            let key = {
                let state_map = states.borrow();
                assert_eq!(state_map.len(), 1, "{case}: expected one image zoom state");
                let (&key, state) = state_map.iter().next().expect("image zoom state");
                assert_eq!(
                    state.base_size,
                    Some(size(px(240.), px(120.))),
                    "{case}: explicit pixel dimensions should define the base size"
                );
                key
            };
            let image_bounds = cx
                .debug_bounds("markdown_image_0")
                .expect("image should be rendered");
            assert_eq!(
                image_bounds.size,
                size(px(240.), px(120.)),
                "{case}: explicit dimensions at 100% must stay unchanged"
            );

            for (zoom, pan, expected_size) in [
                (2.0, point(px(0.), px(0.)), size(px(480.), px(240.))),
                (0.5, point(px(60.), px(30.)), size(px(120.), px(60.))),
            ] {
                {
                    let mut state_map = states.borrow_mut();
                    let state = state_map.get_mut(&key).expect("image zoom state");
                    state.zoom = zoom;
                    state.pan = pan;
                }
                view.update(cx, |_, cx| cx.notify());
                cx.run_until_parked();

                let background_bounds = cx
                    .debug_bounds("zoomable-image-content")
                    .expect("zoomed content box should be rendered");
                let image_bounds = cx
                    .debug_bounds("markdown_image_0")
                    .expect("zoomed image should be rendered");
                assert_eq!(
                    image_bounds.size, expected_size,
                    "{case} at {zoom}x: the image should scale with the zoom content box"
                );
                assert_eq!(
                    background_bounds, image_bounds,
                    "{case} at {zoom}x: the SVG background box should align with the image"
                );
            }

            states
                .borrow_mut()
                .get_mut(&key)
                .expect("image zoom state")
                .reset();
            view.update(cx, |_, cx| cx.notify());
            cx.run_until_parked();
            let image_bounds = cx
                .debug_bounds("markdown_image_0")
                .expect("reset image should be rendered");
            assert_eq!(
                image_bounds.size,
                size(px(240.), px(120.)),
                "{case}: resetting zoom should restore the explicit dimensions"
            );
        }
    }

    #[gpui::test]
    fn percentage_dimensions_follow_the_zoom_content_box(cx: &mut TestAppContext) {
        let image = cx.update(|cx| {
            cx.svg_renderer()
                .render_single_frame(
                    br#"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100"></svg>"#,
                    1.0,
                )
                .expect("test svg should render")
        });
        for (source, base_size) in [
            (
                r#"<img src="diagram.svg" height="50%">"#,
                size(px(200.), px(100.)),
            ),
            (
                r#"<img src="diagram.svg" width="50%">"#,
                size(px(200.), px(100.)),
            ),
            (
                r#"<img src="diagram.svg" width="240" height="50%">"#,
                size(px(240.), px(120.)),
            ),
            (
                r#"<img src="diagram.svg" width="50%" height="120">"#,
                size(px(240.), px(120.)),
            ),
            (
                r#"<img src="diagram.svg" height="100%">"#,
                size(px(200.), px(100.)),
            ),
            (
                r#"<img src="diagram.svg" width="50%" height="50%">"#,
                size(px(200.), px(100.)),
            ),
        ] {
            let (view, states, cx) = add_html_markdown_zoom_view(source, image.clone(), cx);
            let key = {
                let state_map = states.borrow();
                assert_eq!(
                    state_map.len(),
                    1,
                    "{source}: expected one image zoom state"
                );
                let (&key, state) = state_map.iter().next().expect("image zoom state");
                assert_eq!(
                    state.base_size,
                    Some(base_size),
                    "{source}: percentage images should use their intrinsic layout as the base size"
                );
                key
            };
            let image_bounds = cx
                .debug_bounds("markdown_image_0")
                .expect("image should be rendered");
            assert_eq!(
                image_bounds.size, base_size,
                "{source}: intrinsic dimensions at 100% must stay unchanged"
            );

            for (zoom, pan, expected_size) in [
                (
                    2.0,
                    point(px(0.), px(0.)),
                    size(base_size.width * 2.0, base_size.height * 2.0),
                ),
                (
                    0.5,
                    point(
                        (base_size.width - base_size.width * 0.5) / 2.0,
                        (base_size.height - base_size.height * 0.5) / 2.0,
                    ),
                    size(base_size.width * 0.5, base_size.height * 0.5),
                ),
            ] {
                {
                    let mut map = states.borrow_mut();
                    let state = map.get_mut(&key).unwrap();
                    state.zoom = zoom;
                    state.pan = pan;
                }
                view.update(cx, |_, cx| cx.notify());
                cx.run_until_parked();

                let background_bounds = cx
                    .debug_bounds("zoomable-image-content")
                    .expect("zoomed content box should be rendered");
                let image_bounds = cx
                    .debug_bounds("markdown_image_0")
                    .expect("zoomed image should be rendered");
                assert_eq!(
                    image_bounds.size, expected_size,
                    "{source} at {zoom}x: percentage images should scale with the zoom content box"
                );
                assert_eq!(
                    background_bounds, image_bounds,
                    "{source} at {zoom}x: the SVG background box should align with the image"
                );
            }

            states
                .borrow_mut()
                .get_mut(&key)
                .expect("image zoom state")
                .reset();
            view.update(cx, |_, cx| cx.notify());
            cx.run_until_parked();
            let image_bounds = cx
                .debug_bounds("markdown_image_0")
                .expect("reset image should be rendered");
            assert_eq!(
                image_bounds.size, base_size,
                "{source}: resetting zoom should restore the base dimensions"
            );
        }
    }
}
