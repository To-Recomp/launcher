//! The components the screens are made of. GPUI draws boxes and text; these add the look, the
//! keyboard behaviour and the accessibility roles of each control.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::{A11yDisabledExt, SelectableText};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::*;
use gpui_kit::{
    canvas, deferred, div, point, px, relative, svg, Animation, AnimationExt, AnyElement, App,
    Bounds, BoxShadow, ClickEvent, CursorStyle, DispatchPhase, Div, ElementId, FocusHandle,
    FontWeight, HitboxBehavior, Hsla, Interactivity, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Role, ScrollHandle, SharedString, Stateful,
    StyleRefinement, Toggled, Transformation, Window,
};

use super::theme::{alpha, Theme};

pub fn icon(name: &'static str, size: f32, color: Hsla) -> impl IntoElement {
    svg()
        .path(format!("lucide/{name}.svg"))
        .size(px(size))
        .flex_none()
        .text_color(color)
}

/// A shadow inside the box: an outer one fills the whole of a box without a background.
fn inner_ring(color: Hsla, width: f32) -> BoxShadow {
    BoxShadow {
        color,
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(width),
        inset: true,
    }
}

/// The focus ring. The dark line inside it keeps it visible on an accent-filled control.
fn ring(accent: Hsla) -> Vec<BoxShadow> {
    vec![
        inner_ring(gpui_kit::black().opacity(0.6), 3.),
        inner_ring(accent, 2.),
    ]
}

/// A box made a button by [`button`]. It is styled and filled like a `div`; drawing it also tells
/// the scroll areas around it where it is (so keyboard focus is scrolled into view) and screen
/// readers whether it is disabled.
pub struct Button {
    base: Stateful<Div>,
    disabled: bool,
}

impl Styled for Button {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}

impl InteractiveElement for Button {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.base.interactivity()
    }
}

impl StatefulInteractiveElement for Button {}

impl ParentElement for Button {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.base.extend(elements)
    }
}

impl IntoElement for Button {
    type Element = <<Stateful<Div> as A11yDisabledExt>::Output as IntoElement>::Element;

    fn into_element(self) -> Self::Element {
        self.base.a11y_disabled(self.disabled).into_element()
    }
}

/// What makes a box a button: a tab stop with a focus ring, activated by click, Enter or Space,
/// named for screen readers. A disabled one is dimmed and inert.
pub fn button(
    theme: &Theme,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    disabled: bool,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> Button {
    let accent = theme.accent;
    let base = div()
        .id(id)
        .role(Role::Button)
        .aria_label(label.into())
        .flex()
        .items_center()
        .justify_center()
        .flex_none();
    let base = if disabled {
        // Still focusable, though no tab stop: a button that gets disabled while it has the
        // focus must keep it, or Tab and Escape have nowhere to start from.
        base.opacity(0.5).focusable()
    } else {
        base.tab_index(0)
            .cursor(CursorStyle::PointingHand)
            .focus_visible(move |s| s.shadow(ring(accent)))
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                on_click(window, cx)
            })
    };
    Button { base, disabled }
}

/// Shows `text` while the pointer rests on `element`.
pub fn tooltip<E: StatefulInteractiveElement>(element: E, text: impl Into<SharedString>) -> E {
    let text = text.into();
    element.tooltip(move |window, cx| Tooltip::new(text.clone()).build(window, cx))
}

/// Read-only text that can be selected with the mouse and copied, in the parent's text style.
/// Never put it in a truncated box: the selection would not match the shortened text.
pub fn selectable(id: impl Into<ElementId>, text: impl Into<SharedString>) -> impl IntoElement {
    SelectableText::new(id, text)
}

/// The rounded button of the settings rows. A game page tints it with its accent.
pub fn pill(
    theme: &Theme,
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    disabled: bool,
    tinted: bool,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> Button {
    let text = text.into();
    let (border, background) = if tinted {
        (alpha(theme.accent, 0.45), alpha(theme.accent, 0.12))
    } else {
        (theme.border_strong, theme.surface_alt)
    };
    button(theme, id, text.clone(), disabled, on_click)
        .px(px(14.))
        .py(px(6.))
        .rounded_full()
        .border_1()
        .border_color(border)
        .bg(background)
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
        .child(text)
}

/// The small bordered button of banners and the status card.
pub fn outline(
    theme: &Theme,
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> Button {
    let text = text.into();
    let hover = alpha(theme.text, 0.06);
    button(theme, id, text.clone(), false, on_click)
        .px(px(12.))
        .py(px(5.))
        .rounded(px(8.))
        .border_1()
        .border_color(theme.border_strong)
        .text_size(px(12.))
        .whitespace_nowrap()
        .hover(move |s| s.bg(hover))
        .child(text)
}

pub fn toggle(
    theme: &Theme,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on: bool,
    disabled: bool,
    on_change: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    button(theme, id, label, disabled, move |window, cx| {
        on_change(!on, window, cx)
    })
    .role(Role::Switch)
    .aria_toggled(if on { Toggled::True } else { Toggled::False })
    .relative()
    .w(px(44.))
    .h(px(26.))
    .rounded_full()
    .border_1()
    .border_color(theme.border)
    .bg(if on { theme.info } else { theme.control })
    .opacity(1.)
    .child(
        div()
            .absolute()
            .top(px(2.))
            .left(px(if on { 20. } else { 2. }))
            .size(px(20.))
            .rounded_full()
            .bg(theme.text),
    )
}

/// One choice out of a few, side by side.
pub fn segmented(
    theme: &Theme,
    id: &str,
    options: &[SharedString],
    selected: Option<usize>,
    disabled: bool,
    on_select: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let on_select = Rc::new(on_select);
    div()
        .id(SharedString::from(format!("{id}-group")))
        .role(Role::RadioGroup)
        .flex()
        .flex_none()
        .p(px(4.))
        .rounded_full()
        .bg(theme.sunken)
        .children(options.iter().enumerate().map(|(i, option)| {
            let active = selected == Some(i);
            let on_select = on_select.clone();
            button(
                theme,
                SharedString::from(format!("{id}-{i}")),
                option.clone(),
                disabled,
                move |window, cx| on_select(i, window, cx),
            )
            .role(Role::RadioButton)
            .aria_toggled(if active {
                Toggled::True
            } else {
                Toggled::False
            })
            .px(px(20.))
            .py(px(6.))
            .rounded_full()
            .border_1()
            .border_color(gpui_kit::transparent_black())
            .text_size(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(if active { theme.text } else { theme.muted })
            .opacity(1.)
            .when(active, |d| {
                d.bg(theme.surface_raised).border_color(theme.border_strong)
            })
            .child(option.clone())
        }))
}

/// A card of rows.
pub fn group(theme: &Theme, background: Hsla) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .mt(px(8.))
        .border_1()
        .border_color(theme.border)
        .rounded(px(16.))
        .bg(background)
}

pub fn section_title(theme: &Theme, text: impl Into<SharedString>) -> Div {
    div()
        .mt(px(24.))
        .ml(px(16.))
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme.muted)
        .child(text.into())
}

/// A label (and its help) on the left, the control on the right. `first` drops the separator.
pub fn row(
    theme: &Theme,
    first: bool,
    label: impl Into<SharedString>,
    help: Option<SharedString>,
    control: impl IntoElement,
) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_between()
        .gap(px(16.))
        .px(px(16.))
        .py(px(12.))
        .min_h(px(55.))
        .when(!first, |d| d.border_t_1().border_color(theme.border))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                // The text wraps; the control keeps its size.
                .gap(px(2.))
                .min_w(px(160.))
                .child(label.into())
                .when_some(help, |d, help| {
                    d.child(div().text_size(px(12.)).text_color(theme.muted).child(help))
                }),
        )
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_end()
                .gap(px(12.))
                .child(control),
        )
}

/// A progress bar; without a fraction it slides to and fro.
pub fn progress(theme: &Theme, id: &str, fraction: Option<f64>, label: &str) -> impl IntoElement {
    let fill = div().h_full().bg(theme.accent).rounded(px(3.));
    let bar = div()
        .id(SharedString::from(format!("{id}-progress")))
        .role(Role::ProgressIndicator)
        .aria_label(SharedString::from(label.to_string()))
        .aria_min_numeric_value(0.)
        .aria_max_numeric_value(100.)
        .h(px(6.))
        .mt(px(8.))
        .rounded(px(3.))
        .bg(theme.sunken)
        .overflow_hidden();
    match fraction {
        Some(fraction) => bar
            .aria_numeric_value((fraction * 100.).round())
            .child(fill.w(relative(fraction as f32))),
        None => bar.child(
            fill.w(relative(0.3)).with_animation(
                SharedString::from(format!("{id}-slide")),
                Animation::new(Duration::from_millis(2400))
                    .repeat()
                    .with_easing(|t| {
                        // There and back, easing at each end.
                        let there = if t < 0.5 { t * 2. } else { 2. - t * 2. };
                        gpui_kit::ease_in_out(there)
                    }),
                |d, t| d.ml(relative(0.7 * t)),
            ),
        ),
    }
}

pub fn spinner(id: &str, size: f32, color: Hsla) -> impl IntoElement {
    svg()
        .path("lucide/spinner.svg")
        .size(px(size))
        .text_color(color)
        .with_animation(
            SharedString::from(format!("{id}-spin")),
            Animation::new(Duration::from_millis(900)).repeat(),
            |s, t| {
                s.with_transformation(Transformation::rotate(gpui_kit::radians(
                    t * std::f32::consts::TAU,
                )))
            },
        )
}

pub struct SliderState {
    pub min: f64,
    pub max: f64,
    pub step: f64,
    /// What the thumb shows: the dragged value, else the saved one.
    pub value: f64,
}

/// How many decimals `x` is written with.
fn decimals(x: f64) -> usize {
    x.to_string()
        .split_once('.')
        .map_or(0, |(_, after)| after.len())
}

/// The value of the slider's grid nearest to `value`, without the noise of the float sum
/// (0.30000000000000004), which would be shown and written to the game's file.
fn snap(min: f64, max: f64, step: f64, value: f64) -> f64 {
    let steps = ((value - min) / step).round();
    let scale = 10f64.powi(decimals(min).max(decimals(step)) as i32);
    (((min + steps * step) * scale).round() / scale).clamp(min, max)
}

/// The value a key moves the slider to, as a browser's range input does.
fn key_step(state: &SliderState, key: &str) -> Option<f64> {
    let SliderState {
        min,
        max,
        step,
        value,
    } = *state;
    let page = step.max((max - min) / 10.);
    let next = match key {
        "left" | "down" => value - step,
        "right" | "up" => value + step,
        "pagedown" => value - page,
        "pageup" => value + page,
        "home" => return Some(min),
        "end" => return Some(max),
        _ => return None,
    };
    Some(snap(min, max, step, next))
}

/// What the slider reports: a value being dragged, then the one to keep.
#[derive(Debug, Clone, Copy)]
pub enum SliderEvent {
    Preview(f64),
    Commit(f64),
}

/// A track with a thumb, dragged with the mouse or moved with the keyboard.
#[allow(clippy::too_many_arguments)]
pub fn slider(
    theme: &Theme,
    id: &str,
    label: impl Into<SharedString>,
    state: SliderState,
    disabled: bool,
    window: &mut Window,
    cx: &mut App,
    on_event: impl Fn(SliderEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    const THUMB: f32 = 16.;
    let on_event = Rc::new(on_event);
    let share = if state.max > state.min {
        ((state.value - state.min) / (state.max - state.min)).clamp(0., 1.) as f32
    } else {
        0.
    };
    let (keys, accent) = (on_event.clone(), theme.accent);
    let (min, max, step, value) = (state.min, state.max, state.step, state.value);
    // Whether the button went down on the track and is still held. Read when an event comes, not
    // when the track is drawn: a release may arrive before the next frame.
    let held = window
        .use_keyed_state(SharedString::from(format!("{id}-held")), cx, |_, _| {
            Rc::new(Cell::new(false))
        })
        .read(cx)
        .clone();
    let track = canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds: Bounds<Pixels>, hitbox, window, _| {
            if disabled {
                return;
            }
            let value_at = Rc::new(move |x: Pixels| {
                let span = (bounds.size.width - px(THUMB)).max(px(1.));
                let share = ((x - bounds.left() - px(THUMB / 2.)) / span).clamp(0., 1.);
                snap(min, max, step, min + f64::from(share) * (max - min))
            });
            let (down, at, grip) = (on_event.clone(), value_at.clone(), held.clone());
            window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble
                    && e.button == MouseButton::Left
                    && hitbox.is_hovered(window)
                {
                    grip.set(true);
                    down(SliderEvent::Preview(at(e.position.x)), window, cx);
                }
            });
            let (moved, at, grip) = (on_event.clone(), value_at.clone(), held.clone());
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble || !grip.get() {
                    return;
                }
                let event = if e.pressed_button == Some(MouseButton::Left) {
                    SliderEvent::Preview(at(e.position.x))
                } else {
                    // The release happened where the window didn't see it.
                    grip.set(false);
                    SliderEvent::Commit(at(e.position.x))
                };
                moved(event, window, cx);
            });
            window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && e.button == MouseButton::Left && held.get() {
                    held.set(false);
                    on_event(SliderEvent::Commit(value_at(e.position.x)), window, cx);
                }
            });
        },
    )
    .absolute()
    .size_full();

    div()
        .id(SharedString::from(format!("{id}-slider")))
        .role(Role::Slider)
        .aria_label(label.into())
        .aria_numeric_value(value)
        .aria_min_numeric_value(min)
        .aria_max_numeric_value(max)
        .relative()
        .w(px(216.))
        .h(px(20.))
        .flex_none()
        .rounded(px(4.))
        .when(!disabled, |d| {
            d.tab_index(0)
                .cursor(CursorStyle::PointingHand)
                .focus_visible(move |s| s.shadow(ring(accent)))
                .on_key_down(move |e: &KeyDownEvent, window, cx| {
                    let state = SliderState {
                        min,
                        max,
                        step,
                        value,
                    };
                    let Some(next) = key_step(&state, e.keystroke.key.as_str()) else {
                        return;
                    };
                    cx.stop_propagation();
                    keys(SliderEvent::Commit(next), window, cx);
                })
        })
        .child(
            div()
                .absolute()
                .top(px(7.))
                .left_0()
                .w_full()
                .h(px(6.))
                .rounded_full()
                .bg(gpui_kit::black().opacity(0.25))
                .child(
                    div()
                        .h_full()
                        .w(relative(share))
                        .rounded_full()
                        .bg(theme.info),
                ),
        )
        .child(
            div()
                .absolute()
                .top(px(2.))
                .left_0()
                .right(px(THUMB))
                .child(
                    div()
                        .absolute()
                        .left(relative(share))
                        .size(px(THUMB))
                        .rounded_full()
                        .bg(theme.text.opacity(0.85)),
                ),
        )
        .child(track)
        .a11y_disabled(disabled)
        .into_any_element()
}

/// One entry of a [`dropdown`].
pub struct Choice {
    pub label: SharedString,
    /// A small text before the label (a release year).
    pub prefix: Option<SharedString>,
    /// A small text after it ("Planned").
    pub note: Option<SharedString>,
    pub disabled: bool,
}

impl Choice {
    pub fn new(label: impl Into<SharedString>) -> Choice {
        Choice {
            label: label.into(),
            prefix: None,
            note: None,
            disabled: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DropdownEvent {
    Open(usize),
    Highlight(usize),
    Choose(usize),
    Close,
}

fn note_of(theme: &Theme, note: SharedString) -> Div {
    div()
        .text_size(px(11.))
        .font_weight(FontWeight::NORMAL)
        .text_color(theme.muted)
        .child(note)
}

/// The prefix and the label; the note is placed by the caller.
fn named(choice: &Choice, prefix_color: Hsla) -> Div {
    div()
        .flex()
        // Bottom edges: with these sizes it lands on a common baseline.
        .items_end()
        .gap(px(4.))
        .whitespace_nowrap()
        .when_some(choice.prefix.clone(), |d, prefix| {
            d.child(
                div()
                    .text_size(px(11.))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(prefix_color)
                    .child(format!("{prefix} ·")),
            )
        })
        .child(choice.label.clone())
}

/// What a dropdown keeps between frames.
struct Menu {
    /// The closed control's focus; the list closes when it goes elsewhere.
    focus: FocusHandle,
    scroll: ScrollHandle,
    /// Where the control was last drawn, to open the list on the side with room.
    trigger: Rc<Cell<Bounds<Pixels>>>,
}

/// A button that opens a list to choose from. `open` is the highlighted entry while the list
/// shows; `current` is the chosen one, or `shown` when none of the entries is.
#[allow(clippy::too_many_arguments)]
pub fn dropdown(
    theme: &Theme,
    id: &str,
    label: SharedString,
    caption: Option<SharedString>,
    choices: Vec<Choice>,
    // What the control must have room for, besides its own options.
    sizing: &[Choice],
    current: usize,
    open: Option<usize>,
    disabled: bool,
    window: &mut Window,
    cx: &mut App,
    on_event: impl Fn(DropdownEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let on_event = Rc::new(on_event);
    let menu_state =
        window.use_keyed_state(SharedString::from(format!("{id}-menu")), cx, |_, cx| Menu {
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            trigger: Rc::default(),
        });
    let (focus, scroll, bounds) = {
        let menu = menu_state.read(cx);
        (
            menu.focus.clone(),
            menu.scroll.clone(),
            menu.trigger.clone(),
        )
    };
    let focus = focus.tab_stop(!disabled).tab_index(0);
    // Tab, or a click elsewhere, took the focus away.
    if open.is_some() && (disabled || !focus.is_focused(window)) {
        let close = on_event.clone();
        window.defer(cx, move |window, cx| {
            close(DropdownEvent::Close, window, cx)
        });
    }
    let captioned = caption.is_some();
    let count = choices.len();
    let (accent, muted) = (theme.accent, theme.muted);
    // In the closed control the note follows the label.
    let shown = |c: &Choice| {
        named(c, muted).when_some(c.note.clone(), |d, note| {
            d.child(note_of(theme, note).ml(px(8.)))
        })
    };
    let value = choices.get(current).map(shown);

    let (click, key) = (on_event.clone(), on_event.clone());
    let enabled: Vec<bool> = choices.iter().map(|c| !c.disabled).collect();
    let step = move |from: usize, step: isize| -> usize {
        let mut i = from as isize + step;
        while i >= 0 && (i as usize) < enabled.len() {
            if enabled[i as usize] {
                return i as usize;
            }
            i += step;
        }
        from
    };
    let trigger = div()
        .id(SharedString::from(format!("{id}-trigger")))
        .role(Role::ComboBox)
        .aria_label(label)
        .aria_expanded(open.is_some())
        .track_focus(&focus)
        .relative()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .pl(px(14.))
        .pr(px(12.))
        .py(px(8.))
        .min_w(px(if captioned { 132. } else { 216. }))
        .rounded(px(if captioned { 12. } else { 8. }))
        .border_1()
        .border_color(theme.border)
        .bg(theme.control_tint)
        .text_size(px(13.))
        .child(
            div()
                .flex()
                .flex_col()
                .when_some(caption, |d, caption| {
                    d.font_weight(FontWeight::SEMIBOLD).child(
                        div()
                            .mb(px(2.))
                            .text_size(px(11.))
                            .font_weight(FontWeight::NORMAL)
                            .text_color(muted)
                            .child(caption),
                    )
                })
                .children(value)
                // Invisible copies of every text the control may show: they set its width, so
                // it never grows or shrinks when another one is chosen.
                .children(
                    choices
                        .iter()
                        .chain(sizing)
                        .map(|c| div().h_0().overflow_hidden().child(shown(c))),
                ),
        )
        .child({
            let bounds = bounds.clone();
            canvas(move |drawn, _, _| bounds.set(drawn), |_, _, _, _| {})
                .absolute()
                .top_0()
                .left_0()
                .size_full()
        })
        .child(
            svg()
                .path("lucide/chevron-down.svg")
                .size(px(16.))
                .flex_none()
                .text_color(muted)
                .when(open.is_some(), |s| {
                    s.with_transformation(Transformation::rotate(gpui_kit::radians(
                        std::f32::consts::PI,
                    )))
                }),
        )
        .when(disabled, |d| d.opacity(0.5))
        .when(!disabled, |d| {
            let (opening, scrolled) = (scroll.clone(), scroll.clone());
            d.cursor(CursorStyle::PointingHand)
                .focus_visible(move |s| s.border_color(accent).shadow(vec![inner_ring(accent, 1.)]))
                .on_click(move |e: &ClickEvent, window, cx| {
                    // The keyboard is handled by key, below.
                    if !e.is_keyboard() {
                        let event = match open {
                            Some(_) => DropdownEvent::Close,
                            None => {
                                opening.scroll_to_item(current);
                                DropdownEvent::Open(current)
                            }
                        };
                        click(event, window, cx);
                    }
                })
                .on_key_down(move |e: &KeyDownEvent, window, cx| {
                    let name = e.keystroke.key.as_str();
                    let event = match (open, name) {
                        (None, "down" | "up" | "enter" | "space") => DropdownEvent::Open(current),
                        (None, _) => return,
                        (Some(at), "down") => DropdownEvent::Highlight(step(at, 1)),
                        (Some(at), "up") => DropdownEvent::Highlight(step(at, -1)),
                        (Some(_), "home") => DropdownEvent::Highlight(step(usize::MAX, 1)),
                        (Some(_), "end") => DropdownEvent::Highlight(step(count, -1)),
                        (Some(at), "enter" | "space") => DropdownEvent::Choose(at),
                        (Some(_), "escape") => DropdownEvent::Close,
                        _ => return,
                    };
                    if let DropdownEvent::Open(at) | DropdownEvent::Highlight(at) = event {
                        scrolled.scroll_to_item(at);
                    }
                    cx.stop_propagation();
                    window.prevent_default();
                    key(event, window, cx);
                })
        })
        .a11y_disabled(disabled);

    let menu = open.map(|active| {
        // Below the control, unless the window ends too soon there and there is more above.
        let drawn = bounds.get();
        let below = window.viewport_size().height - drawn.bottom() - px(14.);
        let above = drawn.top() - px(14.);
        let wanted = px((count as f32 * 34. + 10.).min(260.));
        let up = below < wanted && above > below;
        let room = if up { above } else { below };
        let list = div()
            .id(SharedString::from(format!("{id}-list")))
            .role(Role::ListBox)
            .flex()
            .flex_col()
            .max_h(room.min(px(260.)).max(px(80.)))
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .p(px(4.))
            .min_w_full()
            .rounded(px(12.))
            .border_1()
            .border_color(theme.border_strong)
            .bg(theme.menu)
            .shadow_lg()
            .children(choices.iter().enumerate().map(|(i, choice)| {
                let (hover, pick) = (on_event.clone(), on_event.clone());
                let selected = i == current;
                let off = choice.disabled;
                div()
                    .id(SharedString::from(format!("{id}-option-{i}")))
                    .role(Role::ListBoxOption)
                    .aria_selected(selected)
                    .aria_label(choice.label.clone())
                    .when(i == active, |d| d.aria_active_descendant())
                    .flex_none()
                    .flex()
                    .items_end()
                    .justify_between()
                    .gap(px(16.))
                    .px(px(12.))
                    .py(px(8.))
                    .rounded(px(8.))
                    .text_size(px(13.))
                    .when(selected, |d| {
                        d.text_color(accent).font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(off, |d| d.opacity(0.45))
                    .when(!off, |d| {
                        d.cursor(CursorStyle::PointingHand)
                            .when(i == active, |d| d.bg(alpha(accent, 0.16)))
                            .on_hover(move |inside, window, cx| {
                                if *inside && i != active {
                                    hover(DropdownEvent::Highlight(i), window, cx);
                                }
                            })
                            .on_click(move |_, window, cx| {
                                pick(DropdownEvent::Choose(i), window, cx)
                            })
                    })
                    .child(named(choice, if selected { accent } else { muted }))
                    .children(choice.note.clone().map(|note| note_of(theme, note)))
            }));
        // A click anywhere else closes the list, and still does what it does there. The control
        // itself is left to toggle it.
        let away = on_event.clone();
        let trigger_bounds = bounds.clone();
        deferred(
            div()
                .absolute()
                .left_0()
                .min_w_full()
                .map(|d| {
                    if up {
                        d.bottom_full().mb(px(6.))
                    } else {
                        d.top_full().mt(px(6.))
                    }
                })
                .occlude()
                .on_mouse_down_out(move |e: &MouseDownEvent, window, cx| {
                    if !trigger_bounds.get().contains(&e.position) {
                        away(DropdownEvent::Close, window, cx);
                    }
                })
                // The focus stays on the control.
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .child(div().relative().child(list).vertical_scrollbar(&scroll)),
        )
        .with_priority(2)
    });

    div()
        .relative()
        .flex()
        .flex_none()
        .flex_col()
        .child(trigger)
        .children(menu)
}

#[cfg(test)]
mod tests {
    use super::{key_step, snap, SliderState};

    #[test]
    fn a_slider_value_carries_no_float_noise() {
        assert_eq!(snap(0., 1., 0.1, 0.31).to_string(), "0.3");
        assert_eq!(snap(0.05, 1., 0.1, 0.34).to_string(), "0.35");
        assert_eq!(snap(0., 10., 3., 10.), 9.);
    }

    #[test]
    fn a_slider_s_page_keys_move_a_tenth_of_its_range() {
        let state = SliderState {
            min: 0.,
            max: 100.,
            step: 1.,
            value: 95.,
        };
        assert_eq!(key_step(&state, "pagedown"), Some(85.));
        assert_eq!(key_step(&state, "pageup"), Some(100.));
        assert_eq!(key_step(&state, "a"), None);
    }
}
