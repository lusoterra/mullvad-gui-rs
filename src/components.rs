//! Mullvad-styled widgets built directly on GPUI `div`s (no external widget
//! library). Every interactive widget takes a handler closure over the root
//! app entity.

use gpui::{
    AnimationExt, AnyElement, App, Context, Div, FontWeight, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Pixels, Stateful, Styled, Window, div, px, rgb, svg,
};

use crate::app::{MullvadApp, Screen};
use crate::theme::*;

pub type Handler = Box<dyn Fn(&mut MullvadApp, &mut Window, &mut Context<MullvadApp>) + 'static>;

thread_local! {
    /// Active element-id scopes (a stack, though at most one is used:
    /// rendering the outgoing screen during a slide transition).
    static ID_SCOPES: std::cell::RefCell<Vec<&'static str>> =
        std::cell::RefCell::new(Vec::new());
}

/// Scope an element id: while a screen transition renders BOTH screens,
/// ids are namespaced so the outgoing screen never shares stateful
/// element ids with the incoming one (shared ids make hover/press state
/// flicker between the two layers).
pub fn sid(id: &str) -> String {
    ID_SCOPES.with(|s| match s.borrow().last() {
        Some(scope) => format!("{scope}-{id}"),
        None => id.to_string(),
    })
}

pub fn push_id_scope(scope: &'static str) {
    ID_SCOPES.with(|s| s.borrow_mut().push(scope));
}

pub fn pop_id_scope() {
    ID_SCOPES.with(|s| {
        s.borrow_mut().pop();
    });
}

pub fn handler<F>(f: F) -> Handler
where
    F: Fn(&mut MullvadApp, &mut Window, &mut Context<MullvadApp>) + 'static,
{
    Box::new(f)
}

/// Monochrome SVG icon tinted with `color` (GPUI svg elements use the
/// element's text color as a mask fill).
pub fn icon(name: &str, size: Pixels) -> gpui::Svg {
    svg()
        .path(format!("icons/{name}.svg"))
        .size(size)
        .text_color(rgb(WHITE))
}

pub fn icon_btn(
    cx: &mut Context<MullvadApp>,
    name: &str,
    size: Pixels,
    on_click: Handler,
) -> AnyElement {
    icon_btn_with_id(cx, name, name, size, on_click)
}

/// Like `icon_btn` but with an explicit element id, for screens that
/// show the same icon more than once (element ids must stay unique).
pub fn icon_btn_with_id(
    cx: &mut Context<MullvadApp>,
    id: &str,
    name: &str,
    size: Pixels,
    on_click: Handler,
) -> AnyElement {
    div()
        .id(sid(id))
        .size(px(32.))
        .flex()
        .items_center()
        .justify_center()
        .child(icon(name, size))
        .hover(|s| s.opacity(0.75))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(move |this, _, w, cx| on_click(this, w, cx)),
        )
        .into_any_element()
}

#[derive(Clone, Copy, PartialEq)]
pub enum BtnKind {
    Primary,
    Ghost,
    Danger,
    Green,
}

pub fn button(
    cx: &mut Context<MullvadApp>,
    id: &str,
    label: &str,
    kind: BtnKind,
    enabled: bool,
    on_click: Handler,
) -> AnyElement {
    // Official Button variants: primary blue/#234161-hover, success
    // green/green80, destructive red/red80 (lib/components/button).
    let (bg, hover_bg, fg) = match kind {
        BtnKind::Primary => (BLUE, BLUE_60, WHITE),
        BtnKind::Ghost => (BLUE_10, BLUE_20, WHITE),
        BtnKind::Danger => (RED, RED_80, WHITE),
        BtnKind::Green => (GREEN, GREEN_80, WHITE),
    };
    let mut el = div()
        .id(sid(id))
        .w_full()
        .h(px(46.))
        .rounded(px(4.))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(16.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(fg))
        .bg(rgb(bg));
    if enabled {
        el = el
            .cursor_pointer()
            .hover(move |s| s.bg(rgb(hover_bg)))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |this, _, w, cx| on_click(this, w, cx)),
            );
    } else {
        el = el.opacity(0.45);
    }
    el.child(
        div()
            .flex_1()
            .min_w(px(0.))
            .text_center()
            .truncate()
            .child(label.to_string()),
    )
    .into_any_element()
}

/// Compact variant of `button` (32px, matching the panel MultiButton
/// height), used for Connect/Disconnect in the connection panel.
pub fn button_sm(
    cx: &mut Context<MullvadApp>,
    id: &str,
    label: &str,
    kind: BtnKind,
    enabled: bool,
    on_click: Handler,
) -> AnyElement {
    let (bg, hover_bg, fg) = match kind {
        BtnKind::Primary => (BLUE, BLUE_60, WHITE),
        BtnKind::Ghost => (BLUE_10, BLUE_20, WHITE),
        BtnKind::Danger => (RED, RED_80, WHITE),
        BtnKind::Green => (GREEN, GREEN_80, WHITE),
    };
    let mut el = div()
        .id(sid(id))
        .w_full()
        .h(px(32.))
        .rounded(px(4.))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(13.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(fg))
        .bg(rgb(bg));
    if enabled {
        el = el
            .cursor_pointer()
            .hover(move |s| s.bg(rgb(hover_bg)))
            .on_mouse_up(MouseButton::Left, cx.listener(move |this, _, w, cx| {
                on_click(this, w, cx)
            }));
    } else {
        el = el.opacity(0.45);
    }
    el.child(
        div()
            .flex_1()
            .min_w(px(0.))
            .text_center()
            .truncate()
            .child(label.to_string()),
    )
    .into_any_element()
}

/// Last rendered state of every switch, keyed by element id. GPUI
/// animations restart from delta 0 whenever an element is remounted,
/// so keying the knob/track animation purely off `checked` replayed
/// the slide on every navigation back into a settings screen (the
/// toggle flicker). Remembering the state here means a switch only
/// animates when its value actually changes; remounts render at the
/// settled position.
struct SwitchMem {
    checked: bool,
    serial: u64,
    from_t: f32,
    anim_start: Option<std::time::Instant>,
}

thread_local! {
    static SWITCH_MEM: std::cell::RefCell<std::collections::HashMap<String, SwitchMem>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

pub fn switch(
    cx: &mut Context<MullvadApp>,
    id: &str,
    checked: bool,
    enabled: bool,
    on_toggle: Handler,
) -> AnyElement {
    let lerp_hex = |a: u32, b: u32, t: f32| -> gpui::Hsla {
        let ca = [
            ((a >> 16) & 0xFF) as f32,
            ((a >> 8) & 0xFF) as f32,
            (a & 0xFF) as f32,
        ];
        let cb = [
            ((b >> 16) & 0xFF) as f32,
            ((b >> 8) & 0xFF) as f32,
            (b & 0xFF) as f32,
        ];
        let mix = |i: usize| (ca[i] + (cb[i] - ca[i]) * t).round() as u32;
        rgb((mix(0) << 16) | (mix(1) << 8) | mix(2)).into()
    };
    let now = std::time::Instant::now();
    let (anim_serial, from_t) = SWITCH_MEM.with(|mem| {
        let mut mem = mem.borrow_mut();
        let e = mem.entry(sid(id)).or_insert(SwitchMem {
            checked,
            serial: 0,
            from_t: if checked { 1.0 } else { 0.0 },
            anim_start: None,
        });
        if e.checked != checked {
            e.from_t = if e.checked { 1.0 } else { 0.0 };
            e.checked = checked;
            e.serial += 1;
            e.anim_start = Some(now);
            (Some(e.serial), e.from_t)
        } else if let Some(start) = e.anim_start {
            if now.duration_since(start) >= std::time::Duration::from_millis(180) {
                e.anim_start = None;
                e.from_t = if checked { 1.0 } else { 0.0 };
                (None, e.from_t)
            } else {
                (Some(e.serial), e.from_t)
            }
        } else {
            (None, if checked { 1.0 } else { 0.0 })
        }
    });
    let target_t = if checked { 1.0 } else { 0.0 };
    let knob = div()
        .absolute()
        .top(px(3.))
        .size(px(20.))
        .rounded_full()
        .bg(rgb(WHITE))
        .shadow_md();
    let knob = match anim_serial {
        Some(serial) => knob.with_animation(
            ("switch-knob", serial),
            gpui::Animation::new(std::time::Duration::from_millis(180))
                .with_easing(gpui::ease_in_out),
            move |el, delta| {
                let t = from_t + (target_t - from_t) * delta;
                el.left(px(2.0 + 24.0 * t))
            },
        )
        .into_any_element(),
        None => knob.left(px(2.0 + 24.0 * target_t)).into_any_element(),
    };
    let track = div().absolute().inset_0().rounded_full();
    let track = match anim_serial {
        Some(serial) => track
            .with_animation(
                ("switch-track", serial),
                gpui::Animation::new(std::time::Duration::from_millis(180))
                    .with_easing(gpui::ease_in_out),
                move |el, delta| {
                    let t = from_t + (target_t - from_t) * delta;
                    el.bg(lerp_hex(0x4A5A6E, GREEN, t))
                },
            )
            .child(knob)
            .into_any_element(),
        None => track
            .bg(rgb(if checked { GREEN } else { 0x4A5A6E }))
            .child(knob)
            .into_any_element(),
    };
    let mut el = div()
        .id(sid(id))
        .w(px(48.))
        .h(px(26.))
        .rounded_full()
        .relative()
        .child(track);
    if enabled {
        el = el.cursor_pointer().on_mouse_up(
            MouseButton::Left,
            cx.listener(move |this, _, w, cx| on_toggle(this, w, cx)),
        );
    } else {
        el = el.opacity(0.4);
    }
    el.into_any_element()
}

pub fn divider() -> Div {
    div().w_full().h(px(1.)).bg(divider_color())
}

pub fn section_title(text: &str) -> Div {
    div()
        .pt(px(20.))
        .pb(px(8.))
        .text_size(px(17.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(WHITE))
        .child(text.to_string())
}

pub fn body_text(text: impl Into<String>) -> Div {
    div()
        .text_size(px(14.))
        .line_height(px(20.))
        .text_color(rgb(CHALK))
        .child(text.into())
}

pub fn small_text(text: impl Into<String>) -> Div {
    div()
        .text_size(px(12.))
        .line_height(px(16.))
        .text_color(text_secondary())
        .child(text.into())
}

/// A full-width settings row: title (+ optional subtitle) on the left,
/// accessory widget (switch, chevron, value text) on the right.
pub fn setting_row(
    id: &str,
    left: Div,
    right: impl IntoElement,
    on_click: Option<Handler>,
    cx: &mut Context<MullvadApp>,
) -> Stateful<Div> {
    let mut row = div()
        .id(sid(id))
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .py(px(12.))
        .px(px(16.))
        .child(div().flex_1().min_w(px(0.)).child(left))
        .child(div().flex().items_center().gap(px(6.)).child(right));
    if let Some(h) = on_click {
        row = row
            .cursor_pointer()
            .hover(|s| s.bg(a(WHITE, 0.04)))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |this, _, w, cx| h(this, w, cx)),
            );
    }
    row
}

pub fn row_label(title: &str, subtitle: Option<String>) -> Div {
    let mut col = div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .text_size(px(15.))
        .text_color(rgb(WHITE))
        .child(title.to_string());
    if let Some(sub) = subtitle {
        col = col.child(small_text(sub));
    }
    col
}

/// Settings-hub style navigation row: a rounded blue card, used by the
/// current Electron settings hub.
pub fn nav_card_row(
    cx: &mut Context<MullvadApp>,
    id: &str,
    title: &str,
    right_text: Option<String>,
    target: Screen,
) -> AnyElement {
    div()
        .id(sid(id))
        .w_full()
        .rounded(px(8.))
        .bg(rgb(BLUE_20))
        .hover(|s| s.bg(rgb(BLUE_40)))
        .px(px(16.))
        .py(px(15.))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .cursor_pointer()
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .text_size(px(15.))
                .text_color(rgb(WHITE))
                .truncate()
                .child(title.to_string()),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(match right_text {
                    Some(t) => div()
                        .text_size(px(14.))
                        .text_color(text_secondary())
                        .child(t),
                    None => div(),
                })
                .child(icon("icon-chevron-right", px(18.)).text_color(text_secondary())),
        )
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(move |this, _, _, cx| {
                this.navigate(target.clone(), cx);
            }),
        )
        .into_any_element()
}

/// Flat navigation row for use inside a grouped card (official settings
/// hub groups related items into one contiguous card).
pub fn nav_group_row(
    cx: &mut Context<MullvadApp>,
    id: &str,
    title: &str,
    right_text: Option<String>,
    target: Screen,
) -> AnyElement {
    div()
        .id(sid(id))
        .w_full()
        .rounded(px(6.))
        .hover(|s| s.bg(a(WHITE, 0.04)))
        .px(px(12.))
        .py(px(13.))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .cursor_pointer()
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .text_size(px(15.))
                .text_color(rgb(WHITE))
                .truncate()
                .child(title.to_string()),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(match right_text {
                    Some(t) => div()
                        .text_size(px(14.))
                        .text_color(text_secondary())
                        .child(t),
                    None => div(),
                })
                .child(icon("icon-chevron-right", px(18.)).text_color(text_secondary())),
        )
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(move |this, _, _, cx| {
                this.navigate(target.clone(), cx);
            }),
        )
        .into_any_element()
}

/// One contiguous rounded card holding grouped rows separated by inset
/// dividers (official settings hub structure).
pub fn nav_group(rows: Vec<AnyElement>) -> AnyElement {
    let mut children: Vec<AnyElement> = Vec::new();
    for (i, row) in rows.into_iter().enumerate() {
        if i > 0 {
            children.push(
                div()
                    .mx(px(12.))
                    .child(divider())
                    .into_any_element(),
            );
        }
        children.push(row);
    }
    div()
        .w_full()
        .rounded(px(8.))
        .bg(rgb(BLUE_20))
        .px(px(4.))
        .py(px(4.))
        .flex()
        .flex_col()
        .children(children)
        .into_any_element()
}

pub fn nav_row(
    cx: &mut Context<MullvadApp>,
    id: &str,
    title: &str,
    subtitle: Option<String>,
    right_text: Option<String>,
    target: Screen,
) -> Stateful<Div> {
    let right: Div = div()
        .flex()
        .items_center()
        .gap(px(6.))
        .child(match right_text {
            Some(t) => div()
                .text_size(px(14.))
                .text_color(text_secondary())
                .child(t),
            None => div(),
        })
        .child(icon("icon-chevron-right", px(18.)).text_color(text_secondary()));
    setting_row(
        id,
        row_label(title, subtitle),
        right,
        Some(handler(move |this, _, cx| {
            this.navigate(target.clone(), cx)
        })),
        cx,
    )
}

pub fn toggle_row(
    cx: &mut Context<MullvadApp>,
    id: &str,
    title: &str,
    subtitle: Option<String>,
    checked: bool,
    enabled: bool,
    on_toggle: Handler,
) -> Stateful<Div> {
    // The row and the switch are separate stateful elements and must
    // not share an id: duplicate ids corrupt GPUI's element state and
    // the switch stops receiving mouse events.
    let switch_el = switch(cx, &format!("{id}-switch"), checked, enabled, on_toggle);
    setting_row(id, row_label(title, subtitle), switch_el, None, cx)
}

pub fn radio_row(
    cx: &mut Context<MullvadApp>,
    id: &str,
    title: &str,
    subtitle: Option<String>,
    selected: bool,
    on_click: Handler,
) -> Stateful<Div> {
    let dot = div()
        .size(px(22.))
        .rounded_full()
        .border_1()
        .border_color(rgb(if selected { CHALK } else { 0x8CA0B5 }))
        .flex()
        .items_center()
        .justify_center()
        .child(if selected {
            div().size(px(12.)).rounded_full().bg(rgb(CHALK))
        } else {
            div().size(px(12.))
        });
    setting_row(id, row_label(title, subtitle), dot, Some(on_click), cx)
}

/// Small rounded label pill, used for active feature indicators on the
/// main screen (matching the official client's connection panel).
pub fn pill(
    cx: &mut Context<MullvadApp>,
    id: &str,
    label: &str,
    on_click: Option<Handler>,
) -> AnyElement {
    let mut el = div()
        .id(sid(id))
        .px(px(8.))
        .py(px(2.))
        .rounded_full()
        .border_1()
        .border_color(a(WHITE, 0.35))
        .bg(a(WHITE, 0.05))
        .text_size(px(11.))
        .max_w(px(220.))
        .text_color(rgb(WHITE));
    if let Some(h) = on_click {
        el = el
            .cursor_pointer()
            .hover(|s| s.bg(a(WHITE, 0.12)))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |this, _, w, cx| h(this, w, cx)),
            );
    }
    el.child(
        div()
            .flex_1()
            .min_w(px(0.))
            .text_center()
            .truncate()
            .child(label.to_string()),
    )
    .into_any_element()
}

pub fn info_banner(text: &str, kind: &str) -> Div {
    let (bg, icon_name) = match kind {
        "error" => (RED_40, "icon-alert-circle"),
        "warning" => (FUR, "icon-alert-circle"),
        _ => (BLUE_40, "icon-info-circle"),
    };
    div()
        .w_full()
        .rounded(px(6.))
        .bg(rgb(bg))
        .px(px(12.))
        .py(px(10.))
        .flex()
        .flex_row()
        .gap(px(10.))
        .items_start()
        .child(icon(icon_name, px(20.)).text_color(rgb(WHITE)))
        .child(
            div()
                .flex_1()
                .text_size(px(13.))
                .line_height(px(18.))
                .text_color(rgb(WHITE))
                .child(text.to_string()),
        )
}

pub fn spinner(size: Pixels) -> gpui::Svg {
    icon("icon-reconnect", size).text_color(rgb(WHITE))
}

pub fn screen_header(
    cx: &mut Context<MullvadApp>,
    title: &str,
    show_back: bool,
    back_target: Option<Screen>,
    right: Option<Div>,
) -> Div {
    let mut left = div().flex().items_center().gap(px(4.)).min_w(px(40.));
    if show_back {
        left = left.child(icon_btn(
            cx,
            "icon-chevron-left",
            px(26.),
            handler(|this, _, cx| {
                this.go_back(cx);
            }),
        ));
    }
    let mut row = div()
        .w_full()
        .h(px(HEADER_H))
        .flex()
        .items_center()
        .justify_between()
        .px(px(8.))
        .bg(rgb(BLUE))
        .child(left)
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .text_center()
                .text_size(px(17.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(WHITE))
                .truncate()
                .child(title.to_string()),
        );
    if let Some(target) = back_target {
        let _ = target; // back always uses history; target kept for call-site clarity
    }
    row = row.child(
        div()
            .min_w(px(40.))
            .flex()
            .justify_end()
            .children(right.into_iter()),
    );
    row
}

#[allow(unused)]
fn _unused(_: &App) {}
