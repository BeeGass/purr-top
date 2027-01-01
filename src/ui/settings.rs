//! In-window preferences. The job list and inspector keep their state behind this page.
use super::{
    queue::Queue,
    theme::{mono, regular},
    *,
};
use crate::Mode;
use egui::{Id, ScrollArea, UiBuilder};
use purr_top::{
    model::Column,
    templates::{Accent, Density, Settings, Templates},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub(crate) enum Section {
    #[default]
    Appearance,
    Table,
    Monitoring,
    Submission,
    Keyboard,
}

const SECTIONS: [(Section, &str, Icon); 5] = [
    (Section::Appearance, "Appearance", Icon::Appearance),
    (Section::Table, "Job table", Icon::Standard),
    (Section::Monitoring, "Monitoring", Icon::Activity),
    (Section::Submission, "New jobs", Icon::NewJob),
    (Section::Keyboard, "Shortcuts", Icon::Keyboard),
];

pub(crate) fn show(
    ui: &mut Ui,
    p: Palette,
    section: &mut Section,
    s: &mut Settings,
    queue: &Queue,
    templates: &Templates,
) -> Option<Action> {
    let page = ui.max_rect();
    let width = (page.width() * 0.21).clamp(198., 252.);
    let left = area(page.left(), page.top(), width, page.height());
    let paint = ui.painter().clone();
    paint.rect_filled(left, 0., p.bar);
    paint.vline(left.right() - 0.5, left.y_range(), (1., p.border_subtle));
    let margin: f32 = if page.height() >= 660. { 32. } else { 16. };
    let top = if cfg!(target_os = "macos") {
        margin.max(40_f32)
    } else {
        margin
    };
    let back = control(
        ui,
        p,
        area(12., top - 4., 128., 34.),
        Some(Icon::Back),
        "Back to jobs",
        Kind::Quiet,
    );
    if back.on_hover_text("Return to the queue   Esc").clicked() {
        return Some(Action::Settings);
    }
    paint.text(
        pos2(26., top + 72.),
        Align2::LEFT_CENTER,
        "Settings",
        semibold(21.),
        p.text,
    );
    let mut title = "";
    for (i, (dest, name, icon)) in SECTIONS.into_iter().enumerate() {
        let r = area(14., top + 102. + i as f32 * 42., width - 28., 38.);
        let choice = ui
            .interact(r, Id::new(("settings-nav", dest)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        if choice.clicked() {
            *section = dest
        }
        let selected = dest == *section;
        choice.widget_info(|| {
            WidgetInfo::selected(WidgetType::SelectableLabel, true, selected, name)
        });
        if selected {
            title = name;
        }
        if selected || choice.hovered() || choice.has_focus() {
            paint.rect_filled(r, 7., if selected { p.selected } else { p.hover });
        }
        if choice.has_focus() {
            paint.rect_stroke(r, 7., (1., p.accent), StrokeKind::Inside);
        }
        let cy = r.center().y;
        icon.paint(
            &paint,
            area(r.left() + 12., cy - 9., 18., 18.),
            if selected { p.accent } else { p.secondary },
        );
        paint.text(
            pos2(r.left() + 42., cy),
            Align2::LEFT_CENTER,
            name,
            if selected {
                semibold(13.5)
            } else {
                regular(13.5)
            },
            if selected { p.text } else { p.secondary },
        );
    }
    let bottom = left.bottom() - 36.;
    Icon::Cat.paint(&paint, area(24., bottom - 13., 26., 26.), p.secondary);
    paint.text(
        pos2(60., bottom),
        Align2::LEFT_CENTER,
        "purr-top",
        semibold(13.),
        p.secondary,
    );
    paint.text(
        pos2(width - 24., bottom),
        Align2::RIGHT_CENTER,
        env!("CARGO_PKG_VERSION"),
        mono(11.5),
        p.muted,
    );

    let available = page.width() - width;
    let main_width = (available - 72.).min(696.);
    let x = left.right() + (available - main_width) / 2.;
    let y = margin + if page.height() >= 660. { 22. } else { 16. };
    paint.text(
        pos2(x, y + 14.),
        Align2::LEFT_CENTER,
        title,
        semibold(24.),
        p.text,
    );
    if !matches!(section, Section::Keyboard) {
        let reset = control(
            ui,
            p,
            area(x + main_width - 96., y - 2., 96., 32.),
            Some(Icon::Undo),
            "Reset",
            Kind::Quiet,
        );
        if reset
            .on_hover_text(format!("Restore {} defaults", title.to_lowercase()))
            .clicked()
        {
            restore(*section, s);
        }
    }
    let body = area(x, y + 54., main_width, (page.height() - y - 70.).max(120.));
    let mut content = ui.new_child(
        UiBuilder::new()
            .id_salt(("preferences", *section))
            .max_rect(body),
    );
    content.set_clip_rect(body.expand(4.).intersect(page));
    let mut result = None;
    ScrollArea::vertical()
        .id_salt(*section)
        .auto_shrink([false, false])
        .show(&mut content, |ui| {
            ui.set_width(main_width - 8.);
            ui.spacing_mut().item_spacing = vec2(8., 0.);
            match section {
                Section::Appearance => appearance(ui, p, s),
                Section::Table => table(ui, p, s),
                Section::Monitoring => {
                    result = monitor(ui, p, s, queue);
                }
                Section::Submission => {
                    result = submission(ui, p, s, templates, queue.mode);
                }
                Section::Keyboard => super::shortcuts::show(ui, p),
            }
        });
    result
}

fn restore(section: Section, s: &mut Settings) {
    let defaults = Settings::default();
    match section {
        Section::Appearance => {
            s.follow_system = false;
            s.light = defaults.light;
            s.accent = defaults.accent;
            s.reduced_motion = defaults.reduced_motion;
            s.remember_window = defaults.remember_window;
        }
        Section::Table => {
            s.density = defaults.density;
            s.hidden = defaults.hidden;
            s.quick_filters = defaults.quick_filters;
            s.row_actions = defaults.row_actions;
            s.row_guides = defaults.row_guides;
            s.progress_bars = defaults.progress_bars;
            s.show_seconds = defaults.show_seconds;
        }
        Section::Monitoring => {
            s.refresh_secs = defaults.refresh_secs;
            s.detail_secs = defaults.detail_secs;
            s.utc = defaults.utc;
            s.follow_logs = defaults.follow_logs;
            s.gpu_strip = defaults.gpu_strip;
            s.telemetry = defaults.telemetry;
        }
        Section::Submission => {
            s.default_template = None;
            s.defaults = defaults.defaults;
        }
        Section::Keyboard => {}
    }
}

fn row(ui: &mut Ui, h: f32) -> Rect {
    ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover())
        .0
}

fn rule(ui: &mut Ui, p: Palette) {
    let r = row(ui, 1.);
    ui.painter()
        .hline(r.x_range(), r.center().y, (1., p.border_subtle));
}

fn caption(ui: &mut Ui, p: Palette, name: &str) {
    let r = row(ui, 30.);
    ui.painter().text(
        r.left_center(),
        Align2::LEFT_CENTER,
        name,
        semibold(14.),
        p.text,
    );
}

fn describe(ui: &Ui, p: Palette, r: Rect, title: &str, hint: &str, space: f32) {
    let region = area(r.left(), r.top(), (r.width() - space).max(1.), r.height());
    if hint.is_empty() {
        fit(ui, region, title, medium(13.5), p.text, false);
    } else {
        fit(
            ui,
            region.translate(vec2(0., -10.)),
            title,
            medium(13.5),
            p.text,
            false,
        );
        let sub = region.translate(vec2(0., 11.));
        if fit(ui, sub, hint, regular(12.5), p.secondary, false) {
            ui.interact(region, ui.id().with(("detail", title)), Sense::hover())
                .on_hover_text(hint);
        }
    }
}

fn toggle(ui: &mut Ui, p: Palette, label: &str, hint: &str, setting: &mut bool) {
    let r = row(ui, if hint.is_empty() { 44. } else { 68. });
    let hit = ui
        .interact(r, ui.id().with(label), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    hit.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, *setting, label));
    if hit.clicked() {
        *setting = !*setting;
    }
    describe(ui, p, r, label, hint, 58.);
    switch(ui, p, r.right_center() - vec2(20., 0.), *setting, &hit);
}

pub(super) fn switch(ui: &Ui, p: Palette, center: Pos2, on: bool, hit: &Response) {
    let t = Rect::from_center_size(center, vec2(34., 20.));
    let paint = ui.painter();
    let fill = match (on, hit.hovered()) {
        (true, true) => p.accent_hover,
        (true, false) => p.button,
        (false, true) => p.border_strong.lerp_to_gamma(p.secondary, 0.28),
        _ => p.border_strong,
    };
    paint.rect_filled(t, 10., fill);
    if hit.has_focus() {
        paint.rect_stroke(t.expand(2.), 12., (1., p.accent), StrokeKind::Outside);
    }
    let x = if on { 7. } else { -7. };
    paint.circle_filled(
        center + vec2(x, 0.),
        if hit.is_pointer_button_down_on() {
            6.5
        } else {
            7.5
        },
        if on { p.button_text } else { p.text },
    );
}

fn options<T: Copy + Eq>(ui: &mut Ui, p: Palette, choices: &[(T, &str)], value: &mut T, r: Rect) {
    ui.painter().rect_filled(r, 7., p.bar);
    ui.painter()
        .rect_stroke(r, 7., (1., p.border_subtle), StrokeKind::Inside);
    let w = (r.width() - 6.) / choices.len() as f32;
    for (i, &(opt, label)) in choices.iter().enumerate() {
        let slot = area(
            r.left() + 3. + w * i as f32,
            r.top() + 3.,
            w,
            r.height() - 6.,
        );
        let hit = control(
            ui,
            p,
            slot,
            None,
            label,
            if *value == opt {
                Kind::Soft
            } else {
                Kind::Quiet
            },
        );
        if hit.clicked() {
            *value = opt
        }
    }
}

fn appearance(ui: &mut Ui, p: Palette, s: &mut Settings) {
    caption(ui, p, "Theme");
    ui.add_space(8.);
    let tiles = row(ui, 148.).shrink2(vec2(3., 0.));
    let w = (tiles.width() - 32.) / 3.;
    for (i, label) in ["Warm Graphite", "Warm Paper", "System"]
        .into_iter()
        .enumerate()
    {
        let tile = area(
            tiles.left() + i as f32 * (w + 16.),
            tiles.top() + 4.,
            w,
            140.,
        );
        let hit = ui
            .interact(tile, ui.id().with(label), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        if hit.clicked() {
            s.follow_system = i == 2;
            if !s.follow_system {
                s.light = i == 1;
            }
        }
        let selected = if s.follow_system {
            i == 2
        } else {
            s.light as usize == i
        };
        hit.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, selected, label));
        let image = area(tile.left(), tile.top(), w, 106.);
        let dark = Palette::with_accent(false, s.accent);
        let paper = Palette::with_accent(true, s.accent);
        if i == 2 {
            // Render two clipped versions of the same window so every line meets.
            let mut left = image;
            left.max.x = image.center().x;
            let mut right = image;
            right.min.x = image.center().x;
            miniature(
                &ui.painter().with_clip_rect(left.intersect(ui.clip_rect())),
                image,
                dark,
            );
            miniature(
                &ui.painter().with_clip_rect(right.intersect(ui.clip_rect())),
                image,
                paper,
            );
        } else {
            miniature(ui.painter(), image, if i == 0 { dark } else { paper });
        }
        let paint = ui.painter();
        if selected || hit.has_focus() {
            paint.rect_stroke(image.expand(2.), 10., (2., p.accent), StrokeKind::Inside);
        } else {
            paint.rect_stroke(
                image,
                8.,
                (
                    1.,
                    if hit.hovered() {
                        p.secondary
                    } else {
                        p.border_strong
                    },
                ),
                StrokeKind::Inside,
            );
        }
        let center = pos2(tile.center().x, tile.bottom() - 13.);
        let text = paint.text(
            center + vec2(if selected { 9. } else { 0. }, 0.),
            Align2::CENTER_CENTER,
            label,
            medium(13.),
            if selected { p.text } else { p.secondary },
        );
        if selected {
            Icon::Check.paint(
                paint,
                area(text.left() - 21., center.y - 8., 16., 16.),
                p.accent_text,
            );
        }
        if i == 2 {
            hit.on_hover_text(if ui.ctx().system_theme().is_some() {
                "Follow the desktop’s light or dark appearance."
            } else {
                "The desktop hasn’t reported a theme. The last manual theme is used."
            });
        }
    }
    ui.add_space(20.);
    rule(ui, p);
    let r = row(ui, 76.);
    describe(
        ui,
        p,
        r,
        "Accent color",
        "Job states keep their own colors.",
        272.,
    );
    let swatches = [
        (Accent::Amber, "Amber"),
        (Accent::Vermilion, "Vermilion"),
        (Accent::Blue, "Blue"),
        (Accent::Teal, "Teal"),
        (Accent::Slate, "Slate"),
    ];
    let start = r.right() - 164.;
    for (i, (accent, name)) in swatches.into_iter().enumerate() {
        let center = pos2(start + 36. * i as f32, r.center().y);
        let hit = ui
            .interact(
                Rect::from_center_size(center, vec2(34., 34.)),
                ui.id().with(name),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        let swatch = Palette::with_accent(p.light, accent);
        let selected = s.accent == accent;
        hit.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, selected, name));
        ui.painter().circle_filled(center, 11., swatch.accent);
        if selected || hit.has_focus() || hit.hovered() {
            ui.painter().circle_stroke(
                center,
                14.,
                (if selected { 1.75 } else { 1. }, swatch.accent),
            );
        }
        if selected {
            ui.painter().text(
                pos2(start - 28., center.y),
                Align2::RIGHT_CENTER,
                name,
                regular(12.5),
                p.secondary,
            );
            Icon::Check.paint(
                ui.painter(),
                Rect::from_center_size(center, vec2(15., 15.)),
                swatch.button_text,
            );
        }
        if hit.on_hover_text(name).clicked() {
            s.accent = accent;
        }
    }
    rule(ui, p);
    toggle(
        ui,
        p,
        "Reduce motion",
        "Open the inspector and update meters instantly.",
        &mut s.reduced_motion,
    );
    rule(ui, p);
    toggle(
        ui,
        p,
        "Remember window position and size",
        "Restore this window the next time you open purr-top.",
        &mut s.remember_window,
    );
    rule(ui, p);
    if !s.follow_system {
        return;
    }
    let r = row(ui, 62.);
    let theme = if p.light {
        "Warm Paper"
    } else {
        "Warm Graphite"
    };
    let msg = if ui.ctx().system_theme().is_none() {
        format!("No system theme reported. Using {theme}.")
    } else {
        format!("Following system  ·  {theme}")
    };
    ui.painter().text(
        r.left_center(),
        Align2::LEFT_CENTER,
        msg,
        regular(12.),
        p.muted,
    );
}

// A miniature of the actual layout, drawn at the display's pixel ratio.
fn miniature(paint: &egui::Painter, frame: Rect, p: Palette) {
    let r = |x: f32, y: f32, w: f32, h: f32| {
        area(
            frame.left() + frame.width() * x,
            frame.top() + y,
            frame.width() * w,
            h,
        )
    };
    paint.rect_filled(frame, 8., p.canvas);
    let bar = r(0., 0., 1., 29.);
    paint.rect_filled(
        bar,
        egui::CornerRadius {
            nw: 8,
            ne: 8,
            sw: 0,
            se: 0,
        },
        p.bar,
    );
    Icon::Cat.paint(
        paint,
        area(frame.left() + 10., frame.top() + 6., 17., 17.),
        p.accent,
    );
    paint.rect_filled(r(0.37, 10., 0.30, 8.), 2., p.selected);
    paint.rect_filled(r(0.79, 9., 0.16, 10.), 2., p.button);
    paint.hline(frame.x_range(), frame.top() + 29., (1., p.border_subtle));
    for (i, status) in [
        Status::Running,
        Status::Pending,
        Status::Guest,
        Status::Completed,
    ]
    .into_iter()
    .enumerate()
    {
        let y = 40. + 17. * i as f32;
        let c = p.text.lerp_to_gamma(p.canvas, 0.52);
        paint.rect_filled(r(0.06, y - 1.5, [0.28, 0.20, 0.24, 0.30][i], 3.), 2., c);
        paint.circle_filled(r(0.45, y, 0., 0.).min, 2.5, p.status(status));
        paint.rect_filled(r(0.49, y - 1.5, 0.13, 3.), 2., p.secondary);
        paint.rect_filled(r(0.73, y - 1., 0.21, 2.), 1., p.border_strong);
        if i == 0 || i == 2 {
            paint.rect_filled(r(0.73, y - 1., if i == 0 { 0.15 } else { 0.09 }, 2.), 1., c);
        }
    }
}

pub(super) fn columns(ui: &mut Ui, p: Palette, s: &mut Settings, per_row: usize) {
    let cols = [
        Column::User,
        Column::Partition,
        Column::Nodes,
        Column::Resources,
        Column::Gpu,
        Column::Memory,
        Column::Priority,
        Column::Started,
        Column::Elapsed,
    ];
    let w = (ui.available_width() + 8.) / per_row as f32 - 8.;
    for group in cols.chunks(per_row) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.;
            for c in group {
                let on = !s.hidden.contains(c);
                let (r, resp) = ui.allocate_exact_size(
                    vec2(w, if per_row == 2 { 26. } else { 34. }),
                    Sense::click(),
                );
                resp.widget_info(|| {
                    WidgetInfo::selected(WidgetType::Checkbox, true, on, c.label())
                });
                let paint = ui.painter();
                if resp.hovered() || resp.has_focus() {
                    paint.rect_filled(r, 4., p.hover);
                }
                let check = area(r.left() + 4., r.center().y - 7., 14., 14.);
                if on {
                    paint.rect_filled(check, 3., p.button);
                    Icon::Check.paint(paint, check, p.button_text);
                } else {
                    paint.rect_stroke(check, 3., (1., p.metadata), StrokeKind::Inside);
                }
                paint.text(
                    r.left_center() + vec2(26., 0.),
                    Align2::LEFT_CENTER,
                    c.label(),
                    regular(13.),
                    p.text,
                );
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() && !s.hidden.remove(c) {
                    s.hidden.insert(*c);
                }
            }
        });
    }
}

fn table(ui: &mut Ui, p: Palette, s: &mut Settings) {
    caption(ui, p, "Layout preset");
    let r = row(ui, 55.);
    let mut density = s.density;
    options(
        ui,
        p,
        &[
            (Density::Spacious, "Spacious"),
            (Density::Standard, "Standard"),
            (Density::Compact, "Compact"),
        ],
        &mut density,
        r.shrink2(vec2(0., 7.)),
    );
    if density != s.density {
        s.preset(density);
    }
    let r = row(ui, 26.);
    let tip = match s.density {
        Density::Spacious => "48 px rows with space for GPU sharing links.",
        Density::Standard => "36 px rows with separate state filters and priority.",
        Density::Compact => "28 px rows with the GPU strip and persistent job actions.",
    };
    ui.painter().text(
        r.left_center(),
        Align2::LEFT_CENTER,
        tip,
        regular(12.5),
        p.secondary,
    );
    ui.add_space(20.);
    rule(ui, p);
    ui.add_space(14.);
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("Visible columns").font(semibold(14.)));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.link("Show all").clicked() {
                s.hidden.clear();
            }
        });
    });
    ui.add_space(4.);
    columns(ui, p, s, 3);
    ui.add_space(14.);
    rule(ui, p);
    ui.add_space(6.);
    toggle(
        ui,
        p,
        "Individual state filters",
        "Use multi-select filters in place of grouped views.",
        &mut s.quick_filters,
    );
    toggle(ui, p, "Always show row actions", "", &mut s.row_actions);
    toggle(ui, p, "Row dividers", "", &mut s.row_guides);
    toggle(ui, p, "Time limit bars", "", &mut s.progress_bars);
    toggle(
        ui,
        p,
        "Show seconds",
        "Display elapsed time and limits as hours, minutes and seconds.",
        &mut s.show_seconds,
    );
}

fn monitor(ui: &mut Ui, p: Palette, s: &mut Settings, queue: &Queue) -> Option<Action> {
    let mut result = None;
    let r = row(ui, 56.);
    let (source, hint) = match queue.mode {
        Mode::Mock => ("Mock cluster", "Jobs run in a simulation on this device."),
        Mode::Cli => (
            "Local purr client",
            "Commands use the scheduler configured for this session.",
        ),
        Mode::Http => (
            "HTTP · Read only",
            "The REST connection provides jobs and node totals.",
        ),
    };
    ui.painter().circle_filled(
        r.left_center() - vec2(-5., 10.),
        3.5,
        p.status(if queue.offline.is_some() {
            Status::Reclaimed
        } else if queue.data.synced.is_none() {
            Status::Pending
        } else {
            Status::Running
        }),
    );
    let mut labels = r;
    labels.min.x += 20.;
    describe(
        ui,
        p,
        labels,
        source,
        queue.offline.as_deref().unwrap_or(hint),
        132.,
    );
    if control(
        ui,
        p,
        area(r.right() - 118., r.center().y - 16., 118., 32.),
        Some(Icon::Refresh),
        "Refresh now",
        Kind::Soft,
    )
    .clicked()
    {
        result = Some(Action::Refresh);
    }
    ui.add_space(12.);
    rule(ui, p);
    ui.add_space(14.);
    caption(ui, p, "Refresh intervals");
    for (title, setting) in [
        ("Job table", &mut s.refresh_secs),
        ("Open inspector", &mut s.detail_secs),
    ] {
        let r = row(ui, 50.);
        describe(ui, p, r, title, "", 245.);
        let choices = Settings::INTERVALS.map(|v| {
            (
                v,
                match v {
                    1 => "1 s",
                    2 => "2 s",
                    5 => "5 s",
                    _ => "10 s",
                },
            )
        });
        options(
            ui,
            p,
            &choices,
            setting,
            area(r.right() - 236., r.top() + 7., 236., 36.),
        );
    }
    let r = row(ui, 34.);
    fit(
        ui,
        r,
        "Scheduler events and manual refreshes can update the queue sooner.",
        regular(12.5),
        p.secondary,
        false,
    );
    ui.add_space(12.);
    rule(ui, p);
    ui.add_space(8.);
    toggle(ui, p, "CPU allocation in toolbar", "", &mut s.telemetry);
    toggle(
        ui,
        p,
        "GPU owners and guests",
        "Expand the per-card strip above the jobs.",
        &mut s.gpu_strip,
    );
    toggle(
        ui,
        p,
        "Follow new log lines",
        "Start at the end of the log when inspecting a job.",
        &mut s.follow_logs,
    );
    let r = row(ui, 58.);
    describe(
        ui,
        p,
        r,
        "Time zone",
        "Start times and lifecycle events.",
        204.,
    );
    options(
        ui,
        p,
        &[(false, "Local"), (true, "UTC")],
        &mut s.utc,
        area(r.right() - 182., r.top() + 11., 182., 36.),
    );
    result
}

fn submission(
    ui: &mut Ui,
    p: Palette,
    s: &mut Settings,
    templates: &Templates,
    mode: Mode,
) -> Option<Action> {
    caption(ui, p, "Starting template");
    ui.label(egui::RichText::new("Choose what fills the form when you start a new job. You can edit it before submitting.").font(regular(13.)).color(p.secondary));
    ui.add_space(18.);
    let default = s.new_job(&Templates::new());
    for (key, spec) in
        std::iter::once((None, &default)).chain(templates.iter().map(|(k, v)| (Some(k), v)))
    {
        let on = s.default_template.as_ref() == key;
        let label = key.map(String::as_str).unwrap_or("Blank job");
        let (r, hit) = ui.allocate_exact_size(vec2(ui.available_width(), 68.), Sense::click());
        hit.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, on, label));
        let paint = ui.painter();
        if hit.hovered() || hit.has_focus() {
            paint.rect_filled(r, 6., p.hover);
        }
        let center = r.left_center() + vec2(15., 0.);
        paint.circle_stroke(center, 7., (1.5, if on { p.accent } else { p.metadata }));
        if on {
            paint.circle_filled(center, 4., p.accent);
        }
        let mut text = r;
        text.min.x += 38.;
        let hint = format!(
            "{}   ·   {} CPUs   ·   {} GPUs   ·   {} GB   ·   {:02}:{:02}:{:02}",
            spec.partition,
            spec.cpus,
            spec.gpus,
            spec.memory_gb,
            spec.time_limit_secs / 3600,
            spec.time_limit_secs / 60 % 60,
            spec.time_limit_secs % 60
        );
        describe(ui, p, text, label, &hint, 6.);
        if hit.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            s.default_template = key.cloned();
        }
        rule(ui, p);
    }
    if s.default_template
        .as_ref()
        .is_some_and(|k| !templates.contains_key(k))
    {
        ui.label(
            egui::RichText::new("The saved template is missing. New jobs will use a blank form.")
                .color(p.danger),
        );
    }
    ui.add_space(24.);
    caption(ui, p, "Blank job defaults");
    ui.label(
        egui::RichText::new(
            "These requests apply only to blank jobs. Saved templates keep their own values.",
        )
        .font(regular(13.))
        .color(p.secondary),
    );
    ui.add_space(10.);
    for (title, suffix, value, min) in [
        ("CPUs", "", &mut s.defaults.cpus, 1_u32),
        ("GPUs", "", &mut s.defaults.gpus, 0),
        ("Memory", " GB", &mut s.defaults.memory_gb, 1),
        ("Time limit", " min", &mut s.defaults.minutes, 1),
    ] {
        let r = row(ui, 50.);
        let paint = ui.painter().clone();
        paint.text(
            r.left_center(),
            Align2::LEFT_CENTER,
            title,
            medium(13.5),
            p.text,
        );
        let at = r.right_center();
        let rail = area(at.x - 180., at.y - 16., 180., 32.);
        paint.rect(rail, 6., p.bar, (1., p.border_subtle), StrokeKind::Inside);
        ui.push_id(title, |ui| {
            ui.spacing_mut().interact_size.y = 26.;
            let change = ui.put(
                rail.shrink2(vec2(35., 3.)),
                egui::DragValue::new(value)
                    .suffix(suffix)
                    .range(min..=u32::MAX)
                    .speed(0.25),
            );
            change.on_hover_text("Drag to adjust or click to type a value");
            let minus = area(rail.left() + 2., rail.top() + 2., 28., 28.);
            let plus = area(rail.right() - 30., rail.top() + 2., 28., 28.);
            if control(ui, p, minus, Some(Icon::Minus), "", Kind::Quiet)
                .on_hover_text(format!("Decrease {title}"))
                .clicked()
            {
                *value = value.saturating_sub(1).max(min);
            }
            if control(ui, p, plus, Some(Icon::Plus), "", Kind::Quiet)
                .on_hover_text(format!("Increase {title}"))
                .clicked()
            {
                *value = value.saturating_add(1);
            }
        });
        rule(ui, p);
    }
    ui.add_space(22.);
    if mode == Mode::Http {
        ui.label("Use the CLI backend to submit jobs.");
    } else {
        ui.label(
            egui::RichText::new("Use Save template in the submission form to add a template here.")
                .font(regular(13.))
                .color(p.secondary),
        );
        ui.add_space(12.);
        if super::button(ui, p, "Open job form", false).clicked() {
            return Some(Action::New);
        }
    }
    None
}
