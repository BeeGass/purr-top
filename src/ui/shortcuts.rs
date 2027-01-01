//! A shortcut reference that also works as a safe rehearsal surface.
use super::{theme::regular, *};
use egui::Key;

const MOD: &str = if cfg!(target_os = "macos") {
    "Cmd"
} else {
    "Ctrl"
};

struct Binding {
    name: &'static str,
    caps: &'static [&'static str],
    keys: &'static [Key],
}

const BINDINGS: &[Binding] = &[
    Binding {
        name: "Search jobs",
        caps: &["/"],
        keys: &[Key::Slash],
    },
    Binding {
        name: "Move selection",
        caps: &["J", "K", "↓", "↑"],
        keys: &[Key::J, Key::K, Key::ArrowDown, Key::ArrowUp],
    },
    Binding {
        name: "Inspect job",
        caps: &["Enter"],
        keys: &[Key::Enter],
    },
    Binding {
        name: "Job actions",
        caps: &["."],
        keys: &[Key::Period],
    },
    Binding {
        name: "Start a new job",
        caps: &["N"],
        keys: &[Key::N],
    },
    Binding {
        name: "Toggle GPU strip",
        caps: &["G"],
        keys: &[Key::G],
    },
    Binding {
        name: "Undo cancellation",
        caps: &["U"],
        keys: &[Key::U],
    },
    Binding {
        name: "Refresh now",
        caps: &["R"],
        keys: &[Key::R],
    },
    Binding {
        name: "Settings",
        caps: &[MOD, ","],
        keys: &[Key::Comma],
    },
    Binding {
        name: "Close or go back",
        caps: &["Esc"],
        keys: &[Key::Escape],
    },
];

fn cap(ui: &Ui, p: Palette, r: Rect, key: &str, active: bool, bound: bool, down: bool) {
    let paint = ui.painter();
    let (body, ink) = if active {
        (p.button, p.button_text)
    } else if bound {
        (p.selected, p.text)
    } else {
        (p.bar, p.muted)
    };
    let edge = if active {
        p.accent
    } else if bound {
        p.metadata
    } else {
        p.border_strong
    };
    let depth = if down { 0. } else { 2. };
    paint.rect_filled(r, 5., edge.gamma_multiply(0.68));
    let face = Rect::from_min_max(r.min + vec2(0., 2. - depth), r.max - vec2(0., depth));
    paint.rect(face, 5., body, (1., edge), StrokeKind::Inside);
    paint.text(
        face.center(),
        Align2::CENTER_CENTER,
        key,
        if bound { semibold(12.5) } else { regular(11.5) },
        ink,
    );
}

pub(super) fn show(ui: &mut Ui, p: Palette) {
    ui.label(egui::RichText::new("Try a job shortcut or select a key below. This page previews it without running the action.").font(regular(13.)).color(p.secondary));
    let short = ui.ctx().content_rect().height() < 640.;
    ui.add_space(if short { 12. } else { 20. });
    let unit = (ui.available_width() / 15.).min(46.);
    let (board, _) = ui.allocate_exact_size(vec2(15. * unit, unit * 5.), Sense::hover());
    let rows = [
        "Esc 1 2 3 4 5 6 7 8 9 0 - = Backspace",
        "Tab Q W E R T Y U I O P [ ] \\",
        "Caps A S D F G H J K L ; ' Enter",
        "Shift Z X C V B N M , . / Shift ↑ Del",
        "Ctrl Fn Alt Meta Space Alt Meta ← ↓ →",
    ];
    let id = ui.id().with("rehearsal");
    let mut selected = ui.data(|d| d.get_temp::<usize>(id)).unwrap_or(1);
    let mut hover = None;
    let mut caps = Vec::new();
    for (i, b) in BINDINGS.iter().enumerate() {
        if ui.input(|a| b.keys.iter().any(|k| a.key_pressed(*k))) {
            selected = i;
        }
    }
    for (y, line) in rows.into_iter().enumerate() {
        let mut x = board.left();
        for (i, label) in line.split(' ').enumerate() {
            let span = match label {
                "Backspace" => 2.,
                "Tab" | "\\" => 1.5,
                "Caps" => 1.75,
                "Enter" if y == 2 => 2.25,
                "Shift" if i == 0 => 2.,
                "Space" => 5.,
                "Ctrl" | "Fn" | "Alt" | "Meta" if i < 4 => 1.25,
                _ => 1.,
            };
            let label = if label == "Meta" {
                if cfg!(target_os = "macos") {
                    "Cmd"
                } else {
                    "Super"
                }
            } else {
                label
            };
            let r = area(x, board.top() + y as f32 * unit, unit * span, unit).shrink(2.5);
            let index = BINDINGS.iter().position(|b| b.caps.contains(&label));
            let mut pressed = false;
            if let Some(b) = index {
                let hit = ui
                    .interact(r, id.with((i, y)), Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand);
                hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, BINDINGS[b].name));
                if hit.hovered() || hit.has_focus() {
                    hover = Some(b);
                }
                if hit.clicked() {
                    selected = b;
                }
                pressed = hit.is_pointer_button_down_on()
                    || ui.input(|a| BINDINGS[b].keys.iter().any(|k| a.key_down(*k)));
            }
            caps.push((r, label, index, pressed));
            x += unit * span;
        }
    }
    ui.add_space(if short { 12. } else { 24. });
    let step = if short { 36. } else { 46. };
    let mut labels = Vec::new();
    let width = (ui.available_width() - 32.) / 2.;
    let (list, _) = ui.allocate_exact_size(vec2(ui.available_width(), 5. * step), Sense::hover());
    for (i, b) in BINDINGS.iter().enumerate() {
        let r = area(
            list.left() + ((i / 5) as f32) * (width + 32.),
            list.top() + (i % 5) as f32 * step,
            width,
            step,
        );
        let hit = ui
            .interact(r, id.with(i), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        hit.widget_info(|| {
            WidgetInfo::selected(WidgetType::SelectableLabel, true, i == selected, b.name)
        });
        if hit.hovered() || hit.has_focus() {
            hover = Some(i);
        }
        if hit.clicked() {
            selected = i;
        }
        labels.push((r, b));
    }
    ui.data_mut(|d| d.insert_temp(id, selected));
    let preview = hover.unwrap_or(selected);
    for (r, label, b, pressed) in caps {
        cap(ui, p, r, label, b == Some(preview), b.is_some(), pressed);
    }
    for (i, (r, b)) in labels.into_iter().enumerate() {
        let paint = ui.painter();
        if i % 5 != 0 {
            paint.hline(r.x_range(), r.top(), (1., p.border_subtle));
        }
        paint.text(
            r.left_center(),
            Align2::LEFT_CENTER,
            b.name,
            medium(13.),
            if preview == i { p.accent_text } else { p.text },
        );
        let mut x = r.right();
        for key in b.caps.iter().rev() {
            let w = if key.len() > 3 && key.is_ascii() {
                53.
            } else if key.len() >= 3 && key.is_ascii() {
                40.
            } else {
                26.
            };
            let k = area(x - w, r.center().y - 12., w, 24.);
            paint.rect(k, 4., p.bar, (1., p.border_strong), StrokeKind::Inside);
            paint.text(
                k.center(),
                Align2::CENTER_CENTER,
                key,
                medium(11.5),
                if preview == i {
                    p.accent_text
                } else {
                    p.secondary
                },
            );
            x -= w + 5.;
            if *key == "," {
                paint.text(
                    pos2(x - 5., r.center().y),
                    Align2::CENTER_CENTER,
                    "+",
                    regular(12.),
                    p.muted,
                );
                x -= 15.;
            }
        }
    }
}
