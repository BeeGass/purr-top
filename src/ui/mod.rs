pub(crate) mod drawer;
mod gpu;
pub(crate) mod icons;
mod index;
#[cfg(test)]
mod measure;
pub(crate) mod queue;
pub(crate) mod settings;
mod shortcuts;
pub(crate) mod submit;
mod table;
pub(crate) mod theme;

use egui::{
    Align2, Color32, CursorIcon, FontId, Pos2, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui,
    WidgetInfo, pos2, vec2,
};
use icons::Icon;
use purr_top::model::Status;
use theme::{Palette, medium, semibold};

pub(crate) enum Action {
    Close,
    Inspect(String),
    Clone(String),
    Rerun(String),
    AskCancel(String),
    Cancel(String),
    Keep,
    New,
    Settings,
    Refresh,
    Undo,
    Help,
}

pub(crate) fn undo_button(ui: &mut Ui, p: Palette) -> Response {
    let (r, _) = ui.allocate_exact_size(vec2(86., 30.), Sense::hover());
    control(ui, p, r, Some(Icon::Undo), "Undo", Kind::Soft).on_hover_text("Undo cancellation  [U]")
}

fn button(ui: &mut Ui, p: Palette, label: &str, primary: bool) -> Response {
    let width = ui
        .painter()
        .layout_no_wrap(label.into(), semibold(12.5), p.text)
        .size()
        .x
        + 24.;
    let (r, _) = ui.allocate_exact_size(vec2(width, 32.), Sense::hover());
    control(
        ui,
        p,
        r,
        None,
        label,
        if primary { Kind::Primary } else { Kind::Soft },
    )
}

#[derive(Clone, Copy)]
enum Kind {
    Primary,
    Soft,
    Quiet,
    Destructive,
}

fn control(
    ui: &mut Ui,
    p: Palette,
    r: Rect,
    icon: Option<Icon>,
    label: &str,
    kind: Kind,
) -> Response {
    let id = ui.next_auto_id();
    ui.skip_ahead_auto_ids(1);
    let resp = ui
        .interact(r, id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    resp.widget_info(|| {
        WidgetInfo::labeled(
            Role::Button,
            ui.is_enabled(),
            if label.is_empty() {
                format!("{:?}", icon.unwrap_or(Icon::More))
            } else {
                label.to_owned()
            },
        )
    });
    let hot = resp.hovered() || resp.has_focus();
    let (bg, fg) = match kind {
        Kind::Primary => (if hot { p.accent_hover } else { p.button }, p.button_text),
        Kind::Soft => (if hot { p.selected } else { p.tag }, p.text),
        Kind::Quiet => (
            if hot { p.hover } else { Color32::TRANSPARENT },
            if hot { p.text } else { p.secondary },
        ),
        Kind::Destructive => (
            if hot {
                p.tint(Status::Failed)
            } else {
                Color32::TRANSPARENT
            },
            p.danger,
        ),
    };
    let stroke = if resp.has_focus() {
        Stroke::new(1.5_f32, p.accent)
    } else {
        Stroke::NONE
    };
    let painter = ui.painter();
    let pressed = resp.is_pointer_button_down_on();
    if resp.has_focus() {
        painter.rect_filled(r.expand(2.), 7., p.accent_tint);
    }
    painter.rect(
        r,
        5.,
        if pressed {
            bg.lerp_to_gamma(fg, 0.08)
        } else {
            bg
        },
        stroke,
        StrokeKind::Inside,
    );
    let font = if matches!(kind, Kind::Primary) {
        semibold(12.5)
    } else {
        medium(12.5)
    };
    let galley = painter.layout_no_wrap(label.into(), font, fg);
    let icon_size = if matches!(icon, Some(Icon::Settings)) {
        19.
    } else {
        16.
    };
    let gap = if icon.is_some() {
        if label.is_empty() {
            icon_size
        } else {
            icon_size + 7.
        }
    } else {
        0.
    };
    let x = r.center().x - (galley.size().x + gap) / 2.;
    let y = r.center().y;
    if let Some(i) = icon {
        i.paint(
            painter,
            Rect::from_center_size(pos2(x + icon_size / 2., y), vec2(icon_size, icon_size)),
            fg,
        );
    }
    if !label.is_empty() {
        painter.galley(pos2(x + gap, y - galley.size().y / 2.), galley, fg);
    }
    resp
}

/// A clock, linked rings and a check stay distinguishable in grayscale.
/// Reserve the filled badge for the single record in the inspector.
fn state_mark(ui: &Ui, p: Palette, status: Status, center: Pos2, size: f32) {
    let painter = ui.painter();
    let color = p.status(status);
    let r = size * 0.405;
    let stroke = Stroke::new(1.35_f32, color);
    let at = |x, y| center + vec2(x, y) * r;
    let line = |a, b| {
        painter.line_segment([a, b], stroke);
    };
    match status {
        Status::Running => {
            painter.circle_filled(center, r, p.tint(status));
            painter.circle_stroke(center, r, stroke);
            painter.circle_filled(center, r * 0.46, color);
        }
        Status::Guest => {
            for (a, b) in [(-0.43, -0.32), (0.43, 0.32)] {
                painter.circle_stroke(at(a, b), r * 0.69, stroke);
            }
        }
        Status::Pending => {
            painter.circle_stroke(center, r, stroke);
            line(at(0., -0.54), center);
            line(center, at(0.43, 0.25));
        }
        Status::Completed => {
            painter.circle_stroke(center, r, stroke);
            line(at(-0.48, 0.02), at(-0.10, 0.39));
            line(at(-0.10, 0.39), at(0.49, -0.36));
        }
        Status::Cancelled => {
            painter.circle_stroke(center, r, stroke);
            line(at(-0.66, 0.66), at(0.66, -0.66));
        }
        Status::Reclaimed => Icon::Undo.paint(
            painter,
            Rect::from_center_size(center, vec2(size + 2., size + 2.)),
            color,
        ),
        Status::Preempted => {
            painter.circle_stroke(center, r, stroke);
            for x in [-0.27, 0.27] {
                line(at(x, -0.38), at(x, 0.38));
            }
        }
        Status::Failed => {
            painter.circle_stroke(center, r, stroke);
            line(at(0., -0.5), at(0., 0.05));
            painter.circle_filled(at(0., 0.48), 0.85, color);
        }
    }
}

fn state_label(ui: &Ui, p: Palette, status: Status, at: Pos2, small: bool) {
    let color = match status {
        Status::Completed | Status::Cancelled => p.secondary,
        Status::Running | Status::Pending => p.text,
        Status::Guest | Status::Preempted | Status::Reclaimed | Status::Failed => p.ink(status),
    };
    state_mark(
        ui,
        p,
        status,
        at + vec2(7., 0.),
        if small { 13. } else { 15. },
    );
    ui.painter().text(
        at + vec2(if small { 19. } else { 22. }, 0.),
        Align2::LEFT_CENTER,
        status.label(),
        medium(if small { 11.5 } else { 12.5 }),
        color,
    );
}

fn pill(ui: &mut Ui, p: Palette, status: Status) -> Response {
    let label = ui
        .painter()
        .layout_no_wrap(status.label().into(), medium(11.5), p.ink(status));
    let (rect, resp) = ui.allocate_exact_size(vec2(label.size().x + 35., 22.), Sense::hover());
    ui.painter().rect_filled(rect, 6., p.tint(status));
    state_label(ui, p, status, rect.left_center() + vec2(8., 0.), true);
    resp
}

fn track(ui: &Ui, r: Rect, p: Palette, owner: f32, guest: f32, color: Color32) {
    let painter = ui.painter();
    painter.rect_filled(r, 4., p.border_strong);
    let mut start = r.left();
    for (part, col) in [(owner, color), (guest, p.status(Status::Guest))] {
        let end = (start + r.width() * part.clamp(0., 1.)).min(r.right());
        if end > start {
            let piece = Rect::from_min_max(pos2(start, r.top()), pos2(end, r.bottom()));
            painter.rect_filled(piece, 4., col);
        }
        start = end;
    }
}

fn fit(ui: &Ui, r: Rect, text: &str, font: FontId, color: Color32, right: bool) -> bool {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(r.width().max(1.));
    let galley = ui.painter().layout_job(job);
    let cut = galley.elided;
    let x = if right {
        r.right() - galley.size().x
    } else {
        r.left()
    };
    ui.painter()
        .galley(pos2(x, r.center().y - galley.size().y / 2.), galley, color);
    cut
}

fn area(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}

#[cfg(test)]
pub(crate) fn test_frame(
    ctx: &egui::Context,
    input: egui::RawInput,
    paint: impl FnMut(&mut Ui),
) -> egui::FullOutput {
    let mut output = ctx.run_ui(input, paint);
    output.textures_delta.clear();
    output
}
