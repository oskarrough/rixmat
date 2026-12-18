//! Every button, field and toggle in the app. Heights, radius, padding and the colours of each
//! state come from here and from `Colors`, so a call site picks a look and never paints one.
//!
//! States: hover lays two steps of the text colour over the fill, press three; selected and
//! on are an accent tint with ordinary text; keyboard focus is one accent ring; disabled is
//! muted and doesn't react.

use crate::theme::Colors;
use rune::tok::radius;
use rune::{Align, Color, Cursor, El, Icon, TextEdit, col, el, icon, row, text, text_input};
use rune_kit::glyphs;

pub(crate) const RADIUS: f32 = radius::SM;
const PX: f32 = 10.0;
/// The gap between a form's rows and between controls side by side.
pub(crate) const GAP: f32 = 8.0;

/// What a button is for; the look follows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Look {
    /// The one action a surface is for: Send, Sign in, Verify.
    Primary,
    /// Any other action in content: Cancel, Copy link, Invite.
    Default,
    /// Chrome and navigation that shouldn't compete with content: Close, Back, Settings.
    Ghost,
    /// Destroys or leaves something: Delete, Sign out, Leave room.
    Danger,
}

struct Paint {
    fill: Color,
    hover: Color,
    press: Color,
    ink: Color,
}

fn paint(look: Look, on: bool, t: Colors) -> Paint {
    if on {
        return Paint {
            fill: t.selected(),
            hover: t.accent.alpha(t.selected().a + 0.08),
            press: t.accent.alpha(t.selected().a + 0.14),
            ink: t.text,
        };
    }
    match look {
        Look::Primary => Paint {
            fill: t.accent,
            hover: t.accent.mix(t.text, 0.12),
            press: t.accent.mix(t.text, 0.2),
            ink: t.on_accent,
        },
        Look::Default => Paint { fill: t.step(2.0), hover: t.step(4.0), press: t.step(5.0), ink: t.text },
        Look::Ghost => Paint { fill: Color::TRANSPARENT, hover: t.hover, press: t.press, ink: t.text },
        Look::Danger => Paint {
            fill: t.danger.alpha(0.14),
            hover: t.danger.alpha(0.22),
            press: t.danger.alpha(0.3),
            ink: t.danger,
        },
    }
}

/// The frame every pressable control shares: role, focus, ring, cursor and state fills.
fn frame(base: El, key: &str, label: &str, p: &Paint, t: Colors) -> El {
    base.key(key.to_owned())
        .role("button")
        .label(label.to_owned())
        .focusable(true)
        .press_on_return()
        .focus_ring(2.0, 1.0, t.accent)
        .cursor(Cursor::Pointer)
        .radius(RADIUS)
        .fill(p.fill)
        .hover_fill(p.hover)
        .press_fill(p.press)
}

fn sized(base: El, t: Colors) -> El {
    base.h(t.control_h()).px(PX).gap(6.0).center()
}

fn label_text(label: &str, ink: Color, t: Colors) -> El {
    text(label.to_owned()).font(t.control_font()).color(ink).shrink().truncate()
}

pub(crate) fn button(key: &str, label: &str, look: Look, t: Colors) -> El {
    let ink = paint(look, false, t).ink;
    pressable(key, label, look, t).child(label_text(label, ink, t))
}

/// A button's frame with no content, for one that shows more than a label (an avatar and name).
pub(crate) fn pressable(key: &str, label: &str, look: Look, t: Colors) -> El {
    sized(frame(row(), key, label, &paint(look, false, t), t), t)
}

/// A button that can't be used now: muted, no hover, no focus.
pub(crate) fn disabled_button(key: &str, label: &str, look: Look, t: Colors) -> El {
    let fill = if look == Look::Ghost { Color::TRANSPARENT } else { t.step(2.0) };
    sized(row(), t)
        .key(key.to_owned())
        .role("button")
        .label(label.to_owned())
        .disabled(true)
        .radius(RADIUS)
        .fill(fill)
        .child(label_text(label, t.text_secondary.alpha(0.6), t))
}

/// A button that stays on or off: the Rooms toggle, Encrypted.
pub(crate) fn toggle(key: &str, label: &str, on: bool, t: Colors) -> El {
    let p = paint(Look::Default, on, t);
    sized(frame(row(), key, label, &p, t), t).checked(on).child(label_text(label, p.ink, t))
}

/// A compact glyph button with an optional count; its label doubles as the tooltip.
pub(crate) fn icon_btn(
    key: &str,
    glyph: &'static Icon,
    count: Option<usize>,
    label: &str,
    on: bool,
    t: Colors,
) -> El {
    let p = paint(Look::Ghost, on, t);
    let name = count.map_or_else(|| label.to_owned(), |n| format!("{label} {n}"));
    let size = t.control_h();
    frame(row(), key, &name, &p, t)
        .h(size)
        .min_w(size)
        .px(if count.is_some() { 7.0 } else { 0.0 })
        .gap(4.0)
        .center()
        .help(label.to_owned())
        .child(icon(glyph, t.body().size + 2.0).color(p.ink))
        .children(count.map(|n| text(n.to_string()).font(t.control_font()).color(p.ink)))
}

/// Mutually exclusive `segment`s drawn as one control.
pub(crate) fn segmented(segments: impl IntoIterator<Item = El>, t: Colors) -> El {
    row().w_fit().h(t.control_h()).gap(2.0).padding(2.0).radius(RADIUS).fill(t.step(2.0)).children(segments)
}

pub(crate) fn segment(key: &str, label: &str, on: bool, t: Colors) -> El {
    let mut p = paint(Look::Ghost, on, t);
    if on {
        p.hover = p.fill;
    }
    frame(row(), key, label, &p, t)
        .h_full()
        .px(PX - 2.0)
        .center()
        .radius(RADIUS - 2.0)
        .a11y_selected(on)
        .child(label_text(label, p.ink, t))
}

/// A full-width row that opens or picks something: a settings section, a theme. Selected rows
/// wear the accent tint.
pub(crate) fn row_btn(key: &str, label: &str, selected: bool, t: Colors) -> El {
    let p = paint(Look::Ghost, selected, t);
    frame(row(), key, label, &p, t).w_full().gap(10.0).px(PX).py(8.0).center_y().a11y_selected(selected)
}

/// The switch a setting row shows; [`switch_row`] makes the whole row its control.
pub(crate) fn switch(on: bool, t: Colors) -> El {
    let (w, h, knob) = (32.0, 18.0, 12.0);
    let inset = (h - knob) / 2.0;
    row().w(w).h(h).center_y().radius(h / 2.0).fill(if on { t.accent } else { t.step(3.0) }).child(
        el().size(knob, knob).radius(knob / 2.0).ml(if on { w - knob - inset } else { inset }).fill(if on {
            t.on_accent
        } else {
            t.text
        }),
    )
}

/// A switch with its label beside it, the pair one control: a form's option.
pub(crate) fn labelled_switch(key: &str, label: &str, on: bool, t: Colors) -> El {
    frame(row(), key, label, &paint(Look::Ghost, false, t), t)
        .role("switch")
        .checked(on)
        .h(t.control_h())
        .px(4.0)
        .gap(GAP)
        .center_y()
        .child(switch(on, t))
        .child(label_text(label, t.text, t))
}

pub(crate) fn switch_row(key: &str, label: &str, detail: &str, on: bool, t: Colors) -> El {
    let copy = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(4.0)
        .child(text(label.to_owned()).font(t.body()).color(t.text).w_full().wrap())
        .child(text(detail.to_owned()).font(t.label()).color(t.text_secondary).w_full().wrap());
    row_btn(key, label, false, t).role("switch").checked(on).py(10.0).child(copy).child(switch(on, t))
}

/// A single-line text field.
pub(crate) fn field(edit: &TextEdit, key: &str, label: &str, placeholder: String, t: Colors) -> El {
    text_input(edit, t.body())
        .key(key.to_owned())
        .label(label.to_owned())
        .single_line()
        .align_y(Align::Center)
        .placeholder(placeholder, t.text_secondary)
        .color(t.text)
        .h(t.control_h())
        .min_w(0.0)
        .px(PX)
        .radius(RADIUS)
        .fill(t.bg)
        .border(1.0, t.card_border)
        .hover_border(t.step(6.0))
        .focus_within_ring(1.0, -1.0, t.accent)
}

/// A [`field`] with a search glyph in front; hand it the field with its handlers attached.
pub(crate) fn search_field(input: El, t: Colors) -> El {
    search_frame(t).focus_within_ring(1.0, -1.0, t.accent).child(
        input
            .grow(1.0)
            .min_w(0.0)
            .px(0.0)
            .fill(Color::TRANSPARENT)
            .border(0.0, Color::TRANSPARENT)
            .focus_within_ring(0.0, 0.0, Color::TRANSPARENT),
    )
}

fn search_frame(t: Colors) -> El {
    row()
        .h(t.control_h())
        .pl(PX - 2.0)
        .pr(PX)
        .gap(6.0)
        .center_y()
        .radius(RADIUS)
        .fill(t.bg)
        .border(1.0, t.card_border)
        .hover_border(t.step(6.0))
        .child(icon(&glyphs::SEARCH, t.body().size).color(t.text_secondary))
}

/// A button drawn as a search field, for a search that opens elsewhere (the palette).
pub(crate) fn search_button(key: &str, placeholder: &str, hint: &str, t: Colors) -> El {
    search_frame(t)
        .key(key.to_owned())
        .role("button")
        .label(placeholder.to_owned())
        .focusable(true)
        .press_on_return()
        .focus_ring(2.0, 1.0, t.accent)
        .cursor(Cursor::Pointer)
        .child(
            text(placeholder.to_owned()).font(t.body()).color(t.text_secondary).grow(1.0).shrink().truncate(),
        )
        .child(text(hint.to_owned()).font(t.label()).color(t.text_secondary))
}

/// A form's main action, at the right edge of its own row.
pub(crate) fn primary_row(action: El) -> El {
    row().w_full().child(rune::spacer()).child(action)
}

/// Every control in every state on one sheet, for `--scene controls`. Hover, press and focus
/// are painted from the same rules the live states use; `scenes.rs` also hovers one real
/// control, to compare.
pub(crate) fn sheet(t: Colors) -> El {
    let heading = |s: &str| text(s.to_owned()).font(t.label()).color(t.text_secondary).w(84.0);
    let states = ["Default", "Hover", "Pressed", "Focus", "Disabled"];
    let header = row().gap(12.0).child(heading("")).children(states.map(|s| heading(s).w(120.0)));
    let looks = [
        (Look::Primary, "Primary"),
        (Look::Default, "Default"),
        (Look::Ghost, "Ghost"),
        (Look::Danger, "Danger"),
    ];
    let mut sheet =
        col().key("controls-sheet").w_full().h_full().padding(24.0).gap(10.0).fill(t.bg).child(header);
    for (look, name) in looks {
        let p = paint(look, false, t);
        let key = |state: &str| format!("sheet-{name}-{state}").to_lowercase();
        sheet = sheet.child(
            row()
                .gap(12.0)
                .center_y()
                .child(heading(name))
                .child(button(&key("default"), name, look, t).w(120.0))
                .child(button(&key("hover"), name, look, t).w(120.0).fill(p.hover))
                .child(button(&key("pressed"), name, look, t).w(120.0).fill(p.press))
                .child(button(&key("focus"), name, look, t).w(120.0).outline(2.0, 1.0, t.accent))
                .child(disabled_button(&key("disabled"), name, look, t).w(120.0)),
        );
    }
    let on = paint(Look::Default, true, t);
    sheet = sheet
        .child(
            row()
                .gap(12.0)
                .center_y()
                .child(heading("Toggle"))
                .child(toggle("sheet-toggle-off", "Off", false, t).w(120.0))
                .child(toggle("sheet-toggle-on", "On", true, t).w(120.0))
                .child(toggle("sheet-toggle-on-hover", "On", true, t).w(120.0).fill(on.hover))
                .child(toggle("sheet-toggle-focus", "Off", false, t).w(120.0).outline(2.0, 1.0, t.accent)),
        )
        .child(
            row()
                .gap(12.0)
                .center_y()
                .child(heading("Icon"))
                .child(icon_btn("sheet-icon", &glyphs::STAR, None, "Star", false, t))
                .child(icon_btn("sheet-icon-count", &glyphs::STAR, Some(3), "Stars", false, t))
                .child(icon_btn("sheet-icon-hover", &glyphs::STAR, None, "Star", false, t).fill(t.step(2.0)))
                .child(icon_btn("sheet-icon-on", &glyphs::STAR_FILLED, Some(3), "Stars", true, t))
                .child(
                    icon_btn("sheet-icon-focus", &glyphs::STAR, None, "Star", false, t)
                        .outline(2.0, 1.0, t.accent),
                ),
        )
        .child(
            row()
                .gap(12.0)
                .center_y()
                .child(heading("Segmented"))
                .child(segmented(
                    [("all", "All", true), ("mentions", "Mentions", false), ("muted", "Muted", false)]
                        .map(|(k, l, on)| segment(&format!("sheet-seg-{k}"), l, on, t)),
                    t,
                ))
                .child(heading("Switch").w(48.0))
                .child(switch(false, t))
                .child(labelled_switch("sheet-switch-on", "Labelled", true, t)),
        )
        .child(
            row()
                .w(640.0)
                .gap(12.0)
                .center_y()
                .child(heading("Field"))
                .child(field(&TextEdit::default(), "sheet-field", "Field", "Placeholder".into(), t).w(150.0))
                .child(field(&typed("Typed text"), "sheet-field-filled", "Field", String::new(), t).w(150.0))
                .child(field(&typed("Focused"), "sheet-field-focus", "Field", String::new(), t).w(150.0)),
        )
        .child(
            row()
                .w(640.0)
                .gap(12.0)
                .center_y()
                .child(heading("Search"))
                .child(
                    search_field(
                        field(&TextEdit::default(), "sheet-search", "Search", "Filter by name".into(), t),
                        t,
                    )
                    .w(200.0),
                )
                .child(search_button("sheet-search-button", "Search", "Ctrl K", t).w(200.0)),
        )
        .child(
            col()
                .w(400.0)
                .gap(4.0)
                .child(row_btn("sheet-row", "", false, t).child(label_text("Row", t.text, t)))
                .child(row_btn("sheet-row-on", "", true, t).child(label_text("Selected row", t.text, t)))
                .child(switch_row("sheet-switch-row", "Switch row", "Its detail line.", true, t)),
        );
    sheet
}

fn typed(s: &str) -> TextEdit {
    let mut edit = TextEdit::default();
    edit.replace_text(s);
    edit
}
