use super::{
    queue::Queue,
    theme::{mono, regular},
    *,
};
use egui::{
    Id, Popup, ScrollArea, UiBuilder,
    text::{LayoutJob, TextFormat, TextWrapping},
};
use egui_extras::{Column as Width, TableBuilder};
use purr_top::{
    model::*,
    templates::{Density, Settings},
};

fn align_right(col: Column) -> bool {
    matches!(
        col,
        Column::Id
            | Column::Resources
            | Column::Gpu
            | Column::Memory
            | Column::Elapsed
            | Column::Priority
            | Column::Started
    )
}

fn column_label(col: Column, small: bool, utc: bool) -> &'static str {
    match col {
        Column::Memory if small => "Mem",
        Column::Started if utc => "Start UTC",
        Column::Started => "Start",
        Column::Priority if small => "Prio",
        Column::Partition if small => "Part",
        Column::Elapsed => "Elapsed / limit",
        Column::Id
        | Column::Name
        | Column::User
        | Column::Partition
        | Column::State
        | Column::Nodes
        | Column::Resources
        | Column::Gpu
        | Column::Memory
        | Column::Priority => col.label(),
    }
}

fn node_list(nodes: &[String]) -> String {
    if nodes.is_empty() {
        return "—".into();
    }
    let first = &nodes[0];
    let prefix = first.trim_end_matches(|c: char| c.is_ascii_digit());
    let tail = &first[prefix.len()..];
    if nodes.len() > 1
        && let Ok(start) = tail.parse::<u32>()
        && nodes.iter().enumerate().all(|(i, name)| {
            name.strip_prefix(prefix)
                .and_then(|s| s.parse::<u32>().ok())
                == start.checked_add(i as u32)
        })
    {
        return format!(
            "{prefix}[{tail}–{}]",
            &nodes[nodes.len() - 1][prefix.len()..]
        );
    }
    nodes.join(", ")
}

fn clock(secs: u64, show_seconds: bool) -> String {
    let (hours, minutes) = (secs / 3600, secs / 60 % 60);
    if show_seconds {
        format!("{hours:02}:{minutes:02}:{:02}", secs % 60)
    } else {
        format!("{hours:02}:{minutes:02}")
    }
}

fn start_time(timestamp: i64, utc: bool) -> Option<(String, String)> {
    let t = chrono::DateTime::from_timestamp(timestamp, 0)?;
    let (time, detail) = if utc {
        (t.fixed_offset(), "%Y-%m-%d %H:%M:%S UTC")
    } else {
        (
            t.with_timezone(&chrono::Local).fixed_offset(),
            "%Y-%m-%d %H:%M:%S %:z",
        )
    };
    Some((
        time.format("%H:%M").to_string(),
        time.format(detail).to_string(),
    ))
}

struct Layout {
    columns: Vec<(Column, f32)>,
    always: bool,
    height: f32,
    header: f32,
    tight: bool,
    width: f32,
    action_width: f32,
}

impl Layout {
    fn new(w: f32, s: &Settings, drawer: bool) -> Self {
        use Column::*;
        let tight = s.density == Density::Compact || w < 1040.;
        let always = s.row_actions && !drawer;
        let height = match s.density {
            Density::Spacious => 48.,
            Density::Standard => 36.,
            Density::Compact => 28.,
        };
        let mut columns: Vec<_> = Column::ALL
            .into_iter()
            .filter(|c| !s.hidden.contains(c))
            .map(|c| {
                let (min, normal) = match c {
                    Name => (156., 186.),
                    Id => (78., 84.),
                    State => (108., 124.),
                    User => (68., 84.),
                    Partition => (76., 84.),
                    Nodes => (100., 120.),
                    Resources => (64., 72.),
                    Gpu => (76., 92.),
                    Memory => (68., 90.),
                    Priority => (58., 76.),
                    // Reserve the full readings so switching precision never moves a column.
                    Started => (92., 102.),
                    Elapsed => (164., 180.),
                };
                (c, if tight { min } else { normal })
            })
            .collect();
        let action_width = if always { 120. } else { 44. };
        let mut width = columns.iter().map(|v| v.1).sum::<f32>() + action_width;
        if drawer {
            // Keep the stable job key and status visible at minimum window width.
            for drop in [
                Started, Priority, Partition, User, Memory, Resources, Gpu, Elapsed, Nodes,
            ] {
                if width <= w {
                    break;
                }
                if let Some(i) = columns.iter().position(|(col, _)| *col == drop) {
                    width -= columns.remove(i).1;
                }
            }
        }
        let extra = (w - width).max(0.);
        let weight = |col| match col {
            Name => 4.,
            Id => 0.,
            Nodes => 1.5,
            Resources | Memory | Gpu => 0.6,
            User | Partition | State | Priority | Elapsed | Started => 1.,
        };
        let sum = columns.iter().map(|(c, _)| weight(*c)).sum::<f32>();
        for (c, x) in &mut columns {
            *x += extra * weight(*c) / sum;
        }
        Self {
            columns,
            always,
            height,
            header: if tight { 30. } else { 34. },
            tight,
            width: width.max(w),
            action_width,
        }
    }

    fn content(&self, r: Rect, col: Column) -> Rect {
        let mut t = r.shrink2(vec2(if self.tight { 8. } else { 12. }, 0.));
        match col {
            Column::Name => t.min.x = r.left() + 22.,
            Column::Id => t.max.x -= 4.,
            Column::State => t.min.x += 4.,
            Column::User
            | Column::Partition
            | Column::Nodes
            | Column::Resources
            | Column::Gpu
            | Column::Memory
            | Column::Priority
            | Column::Elapsed
            | Column::Started => {}
        }
        t
    }
}
// Both input paths use this order. Construct the owned action only on activation.
type RowAction = (Icon, &'static str, fn(String) -> Action);
const ROW_ACTIONS: &[RowAction] = &[
    (Icon::Inspect, "Inspect", Action::Inspect),
    (Icon::Clone, "Clone to submit", Action::Clone),
    (Icon::Rerun, "Rerun", Action::Rerun),
    (Icon::Stop, "Cancel job", Action::AskCancel),
];

impl Queue {
    fn available_actions(&self, job: &JobRecord) -> &'static [RowAction] {
        if self.mode == crate::Mode::Http || self.busy {
            &ROW_ACTIONS[..1]
        } else if job.state.is_active() {
            ROW_ACTIONS
        } else {
            &ROW_ACTIONS[..ROW_ACTIONS.len() - 1]
        }
    }

    pub(super) fn table(&mut self, ui: &mut Ui, p: Palette, s: &Settings) -> Option<Action> {
        let layout = Layout::new(ui.available_width(), s, self.drawer_open);
        if layout.width > ui.available_width() + 0.1 {
            return ScrollArea::horizontal()
                .id_salt("column-pan")
                .show(ui, |ui| {
                    ui.set_width(layout.width);
                    self.rows(ui, p, s, &layout)
                })
                .inner;
        }
        self.rows(ui, p, s, &layout)
    }

    fn rows(&mut self, ui: &mut Ui, p: Palette, s: &Settings, layout: &Layout) -> Option<Action> {
        let panel = ui.max_rect();
        let top = panel.top() + layout.header;
        let clip = ui
            .clip_rect()
            .intersect(panel)
            .intersect(Rect::from_min_max(
                pos2(panel.left(), top),
                panel.right_bottom(),
            ));
        let guides = s.row_guides.then(|| {
            let strength = match s.density {
                Density::Spacious => 0.52,
                Density::Standard => 0.36,
                Density::Compact => 0.24,
            };
            (
                ui.painter().with_clip_rect(clip),
                p.border_subtle.gamma_multiply(strength),
            )
        });
        let mut builder = TableBuilder::new(ui)
            .cell_margin(egui::Margin::ZERO)
            .id_salt("queue")
            .sense(Sense::click())
            .striped(false)
            .resizable(false)
            .auto_shrink([false, false])
            .animate_scrolling(false)
            .drag_to_scroll(egui::scroll_area::DragScroll::Never);
        for (_, width) in &layout.columns {
            builder = builder.column(Width::exact(*width).clip(true));
        }
        builder = builder.column(Width::exact(layout.action_width).clip(true));
        if std::mem::take(&mut self.reveal) && !self.visible.is_empty() {
            builder = builder.scroll_to_row(self.selected_index().unwrap_or(0), None);
        }
        let mut sort = None;
        let header = builder.header(layout.header, |mut row| {
            for &(c, _) in &layout.columns {
                let (_, hit) = row.col(|ui| {
                    let r = ui.max_rect();
                    let paint = ui.painter();
                    paint.rect_filled(
                        r,
                        0.,
                        if ui.rect_contains_pointer(r) {
                            p.hover
                        } else {
                            p.canvas
                        },
                    );
                    paint.hline(r.x_range(), r.bottom() - 0.5, (1., p.border_subtle));
                    let mut t = layout.content(r, c);
                    let right = align_right(c);
                    let current = c == self.sort;
                    let label = column_label(c, layout.tight, s.utc);
                    if current {
                        let label_width = paint
                            .layout_no_wrap(
                                label.into(),
                                medium(if layout.tight { 11. } else { 12. }),
                                p.text,
                            )
                            .size()
                            .x;
                        let x = if right {
                            (t.right() - label_width - 21.).max(t.left())
                        } else {
                            (t.left() + label_width + 6.).min(t.right() - 15.)
                        };
                        if self.descending {
                            Icon::SortDown
                        } else {
                            Icon::SortUp
                        }
                        .paint(
                            paint,
                            area(x, t.center().y - 7., 14., 14.),
                            p.text,
                        );
                        if right {
                            t.min.x += 16.
                        } else {
                            t.max.x -= 16.
                        }
                    }
                    fit(
                        ui,
                        t,
                        label,
                        medium(if layout.tight { 11. } else { 12. }),
                        if current { p.text } else { p.muted },
                        right,
                    );
                });
                if hit
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(format!("Sort by {}", c.label()))
                    .clicked()
                {
                    sort = Some(c);
                }
            }
            row.col(|ui| {
                let r = ui.max_rect();
                let paint = ui.painter();
                paint.rect_filled(r, 0., p.canvas);
                paint.hline(r.x_range(), r.bottom() - 0.5, (1., p.border_subtle));
                if layout.always {
                    paint.text(
                        r.center(),
                        Align2::CENTER_CENTER,
                        "Actions",
                        medium(11.5),
                        p.muted,
                    );
                }
            });
        });
        let mut controls = vec![];
        let mut result = None;
        header.body(|body| {
            body.rows(layout.height, self.visible.len(), |mut row| {
                let job = &self.data.jobs[self.visible[row.index()]];
                let selected = self.selected.as_ref() == Some(&job.id);
                let confirming = self.is_confirming(job);
                let assignment = self.cards.get(&job.id);
                let paired = assignment
                    .is_some_and(|a| a.peers.iter().any(|id| Some(id) == self.selected.as_ref()));
                row.set_selected(selected);
                let mut jump = None;
                for &(col, _) in &layout.columns {
                    row.col(|ui| {
                        let r = ui.max_rect();
                        if !ui.is_rect_visible(r) {
                            return;
                        }
                        if paired && !selected {
                            ui.painter().rect_filled(
                                r,
                                0.,
                                p.tint(Status::Guest).gamma_multiply(0.45),
                            );
                        }
                        if col == Column::Name && selected {
                            ui.painter().rect_filled(
                                area(r.left(), r.top(), 2., r.height()),
                                0.,
                                p.accent,
                            );
                        }
                        if let Some(peer) = cell(ui, p, layout, col, job, assignment, s) {
                            jump = Some(peer)
                        }
                    });
                }
                let mut slot = Rect::NOTHING;
                row.col(|ui| {
                    slot = ui.max_rect();
                    if paired && !selected {
                        ui.painter().rect_filled(
                            slot,
                            0.,
                            p.tint(Status::Guest).gamma_multiply(0.45),
                        );
                    }
                });
                let hit = row.response().on_hover_cursor(CursorIcon::PointingHand);
                if let Some((paint, color)) = &guides {
                    paint.hline(
                        hit.rect.left() + 22. ..=hit.rect.right() - 20.,
                        hit.rect.bottom() - 0.5,
                        (1., *color),
                    );
                }
                let menu_id = Id::unique(("row-menu", &job.id));
                let hot = hit.contains_pointer();
                if hit.secondary_clicked() {
                    hit.ctx
                        .data_mut(|d| d.insert_temp(menu_id.with("focused-action"), 0usize));
                    Popup::open_id(&hit.ctx, menu_id);
                }
                if hot
                    || selected
                    || confirming
                    || layout.always
                    || Popup::is_id_open(&hit.ctx, menu_id)
                {
                    controls.push((slot, job, selected, confirming, menu_id));
                }
                if let Some(id) = jump {
                    result = Some(Action::Inspect(id));
                } else if hit.clicked() && !confirming {
                    result = Some(Action::Inspect(job.id.clone()));
                }
            })
        });
        let mut overlay = ui.new_child(UiBuilder::new().id_salt("actions").max_rect(clip));
        overlay.set_clip_rect(clip);
        for (slot, job, selected, confirming, menu_id) in controls {
            let mut row_ui = overlay.new_child(UiBuilder::new().id_salt(&job.id).max_rect(slot));
            let action = if confirming {
                let end = slot.right().min(clip.right());
                let r = area(end - 222., slot.top(), 222., slot.height());
                let mut start = panel.left();
                for (_, w) in &layout.columns {
                    if start + w > r.left() + 7. {
                        break;
                    }
                    start += w;
                }
                let bg = if selected { p.selected } else { p.hover };
                row_ui.painter().rect_filled(
                    area(start, slot.top(), end - start, slot.height() - 1.),
                    0.,
                    bg,
                );
                self.actions(&mut row_ui, p, r, job, true)
            } else if layout.always && !Popup::is_id_open(ui.ctx(), menu_id) {
                self.actions(&mut row_ui, p, slot.shrink2(vec2(4., 0.)), job, false)
            } else {
                self.menu(&mut row_ui, p, slot, job, menu_id)
            };
            if action.is_some() {
                result = action
            }
        }
        if let Some(col) = sort {
            self.descending = if self.sort == col {
                !self.descending
            } else {
                align_right(col)
            };
            self.sort = col;
            self.reveal = true;
            self.reindex(false);
        }
        if self.visible.is_empty() {
            let center = clip.center();
            let filtered = self.filter != JobFilter::default();
            let msg = if filtered {
                "No matching jobs"
            } else if self.offline.is_some() {
                "Waiting for a connection"
            } else if self.data.synced.is_none() {
                "Loading jobs…"
            } else {
                "No jobs in this queue"
            };
            Icon::Search.paint(
                ui.painter(),
                Rect::from_center_size(center - vec2(0., 42.), vec2(26., 26.)),
                p.muted,
            );
            ui.painter()
                .text(center, Align2::CENTER_CENTER, msg, semibold(16.), p.text);
            if filtered
                && control(
                    ui,
                    p,
                    area(center.x - 66., center.y + 24., 132., 32.),
                    None,
                    "Reset filters",
                    Kind::Soft,
                )
                .clicked()
            {
                self.filter = JobFilter::default();
                self.reindex(true);
            }
        }
        result
    }

    fn menu(&self, ui: &mut Ui, p: Palette, slot: Rect, job: &JobRecord, id: Id) -> Option<Action> {
        let rect = Rect::from_center_size(slot.center() - vec2(3., 0.), vec2(30., 26.));
        let hit =
            control(ui, p, rect, Some(Icon::More), "", Kind::Quiet).on_hover_text("Job actions");
        let mut result = None;
        if hit.clicked() {
            ui.data_mut(|d| d.insert_temp(id.with("focused-action"), 0usize));
        }
        Popup::from_toggle_button_response(&hit)
            .id(id)
            .frame(egui::Frame::popup(ui.style()).inner_margin(5))
            .show(|ui| {
                ui.set_width(176.);
                ui.spacing_mut().item_spacing.y = 1.;
                let actions = self.available_actions(job);
                let limit = actions.len();
                let index_id = id.with("focused-action");
                let mut index = ui
                    .data(|d| d.get_temp::<usize>(index_id))
                    .unwrap_or(0)
                    .min(limit - 1);
                let by_key = ui.input_mut(|i| {
                    if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                        index = (index + 1) % limit;
                    }
                    if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                        index = (index + limit - 1) % limit;
                    }
                    i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                });
                for (current, &(icon, label, action)) in actions.iter().enumerate() {
                    let cancel = matches!(icon, Icon::Stop);
                    if cancel {
                        ui.separator();
                    }
                    let (r, btn) = ui.allocate_exact_size(vec2(176., 31.), Sense::click());
                    if btn.hovered() && ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO) {
                        index = current;
                    }
                    if current == index || btn.has_focus() {
                        ui.painter().rect_filled(r, 4., p.hover);
                    }
                    let col = if cancel { p.danger } else { p.text };
                    icon.paint(
                        ui.painter(),
                        area(r.left() + 9., r.center().y - 8., 16., 16.),
                        if cancel { p.danger } else { p.secondary },
                    );
                    ui.painter().text(
                        r.left_center() + vec2(35., 0.),
                        Align2::LEFT_CENTER,
                        label,
                        regular(13.),
                        col,
                    );
                    btn.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
                    if btn.on_hover_cursor(CursorIcon::PointingHand).clicked()
                        || (by_key && current == index)
                    {
                        result = Some(action(job.id.clone()));
                        ui.close();
                    }
                }
                ui.data_mut(|d| d.insert_temp(index_id, index));
            });
        result
    }

    fn actions(
        &self,
        ui: &mut Ui,
        p: Palette,
        r: Rect,
        j: &JobRecord,
        confirm: bool,
    ) -> Option<Action> {
        if confirm {
            let y = r.center().y;
            let id = &j.id;
            ui.painter().text(
                pos2(r.left() + 4., y),
                Align2::LEFT_CENTER,
                "Cancel?",
                medium(12.),
                p.text,
            );
            if control(
                ui,
                p,
                area(r.left() + 64., y - 13., 82., 26.),
                None,
                "Confirm",
                Kind::Destructive,
            )
            .clicked()
            {
                return Some(Action::Cancel(id.clone()));
            }
            if control(
                ui,
                p,
                area(r.right() - 70., y - 13., 66., 26.),
                None,
                "Keep",
                Kind::Soft,
            )
            .clicked()
            {
                return Some(Action::Keep);
            }
            return None;
        }
        let slot = r.width() / ROW_ACTIONS.len() as f32;
        for (i, &(icon, label, action)) in self.available_actions(j).iter().enumerate() {
            let cancel = matches!(icon, Icon::Stop);
            let b = area(
                r.left() + i as f32 * slot + 1.,
                r.center().y - 13.,
                slot - 2.,
                26.,
            );
            let hit = control(
                ui,
                p,
                b,
                Some(icon),
                "",
                if cancel && ui.rect_contains_pointer(b) {
                    Kind::Destructive
                } else {
                    Kind::Quiet
                },
            );
            if hit
                .on_hover_text(if cancel { "Cancel" } else { label })
                .clicked()
            {
                return Some(action(j.id.clone()));
            }
        }
        None
    }
}

#[derive(Default)]
pub(super) struct Placement {
    devices: Vec<String>,
    peers: Vec<String>,
    borrowing: bool,
}

pub(super) fn assignments(cards: &[GpuSlot]) -> std::collections::BTreeMap<String, Placement> {
    let mut by_id = std::collections::BTreeMap::<String, Placement>::new();
    for g in cards {
        for (id, peer, borrowing) in [
            (&g.owner_job, &g.guest_job, false),
            (&g.guest_job, &g.owner_job, true),
        ] {
            if let Some(id) = id {
                let a = by_id.entry(id.clone()).or_default();
                a.devices.push(format!("{}:{}", g.node, g.index));
                a.borrowing |= borrowing;
                if let Some(peer) = peer
                    && !a.peers.contains(peer)
                {
                    a.peers.push(peer.clone());
                }
            }
        }
    }
    by_id
}

fn time_pair(job: &JobRecord, seconds: bool) -> (String, String) {
    let elapsed = if job.state == JobState::Pending {
        "—".into()
    } else {
        clock(job.elapsed_secs, seconds)
    };
    let limit = if job.time_limit_secs == 0 {
        "—".into()
    } else {
        clock(job.time_limit_secs, seconds)
    };
    (elapsed, limit)
}

fn timing(ui: &Ui, p: Palette, r: Rect, job: &JobRecord, s: &Settings, font: FontId) {
    let live = job.state == JobState::Running;
    let (elapsed, limit) = time_pair(job, s.show_seconds);
    let ink = if live { p.text } else { p.secondary };
    let mut label = LayoutJob::simple_singleline(elapsed, font.clone(), ink);
    let digits = if s.show_seconds { 8 } else { 5 };
    label.append(
        &format!(" / {limit:>digits$}"),
        0.,
        TextFormat::simple(font, p.muted),
    );
    label.wrap = TextWrapping::truncate_at_width(r.width());
    let text = ui.painter().layout_job(label);
    let left = r.right() - text.size().x;
    let y = r.center().y;
    ui.painter()
        .galley(pos2(left, y - text.size().y / 2.), text, ink);

    // Keep the bar with its own reading, clear of Memory and the action gutter.
    if s.progress_bars && live && job.time_limit_secs > 0 {
        let f = (job.elapsed_secs as f32 / job.time_limit_secs as f32).min(1.);
        let value = if s.reduced_motion {
            f
        } else {
            ui.ctx()
                .animate_value_with_time(Id::unique(("elapsed", &job.id)), f, 0.2)
        };
        let color = if f >= 0.9 { p.accent } else { p.secondary };
        let top = y + if r.height() <= 28. { 8. } else { 10. };
        track(
            ui,
            area(left, top, r.right() - left, 2.),
            p,
            value,
            0.,
            color,
        );
    }
    ui.interact(
        ui.max_rect(),
        ui.scope_id().with("cell-tip"),
        Sense::hover(),
    )
    .on_hover_ui(|ui| {
        let (elapsed, limit) = time_pair(job, true);
        ui.label(format!("{elapsed} elapsed · {limit} limit"));
    });
}

fn peer_link(ui: &Ui, p: Palette, r: Rect, placement: &Placement, peer: &str) -> bool {
    let (verb, role) = if placement.borrowing {
        ("Borrows from", Status::Running)
    } else {
        ("Lends to", Status::Guest)
    };
    let mut label = LayoutJob::simple_singleline(format!("{verb} "), regular(11.5), p.secondary);
    label.append(
        &format!("#{peer}"),
        0.,
        TextFormat::simple(mono(11.5), p.ink(role)),
    );
    if placement.peers.len() > 1 {
        label.append(
            &format!(" +{}", placement.peers.len() - 1),
            0.,
            TextFormat::simple(regular(11.5), p.secondary),
        );
    }
    label.wrap = TextWrapping::truncate_at_width(r.width());
    let text = ui.painter().layout_job(label);
    let rect = area(r.left(), r.center().y, text.size().x, 22.);
    let hit = ui.interact(rect, ui.scope_id().with(("peer", peer)), Sense::click());
    hit.widget_info(|| WidgetInfo::labeled(Role::Link, true, text.text()));
    if hit.hovered() || hit.has_focus() {
        ui.painter()
            .hline(rect.x_range(), rect.bottom() - 2.5, (1., p.ink(role)));
    }
    ui.painter().galley(
        rect.left_center() - vec2(0., text.size().y / 2.),
        text,
        p.secondary,
    );
    hit.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(format!(
            "Inspect #{peer} · {}",
            placement.devices.join(", ")
        ))
        .clicked()
}

fn cell(
    ui: &mut Ui,
    p: Palette,
    l: &Layout,
    c: Column,
    j: &JobRecord,
    placement: Option<&Placement>,
    s: &Settings,
) -> Option<String> {
    use Column::*;
    let mut r = l.content(ui.max_rect(), c);
    let mono_size = if l.tight { 11.5 } else { 12.5 };
    let mut tip = None;
    match c {
        State => {
            state_label(ui, p, j.status(), r.left_center(), l.tight);
            tip = j.reclaim_reason.clone().or_else(|| match j.status() {
                Status::Guest => {
                    Some("Running on a lent GPU. Its owner can reclaim the card.".into())
                }
                Status::Preempted => Some("A higher priority job displaced this job.".into()),
                Status::Reclaimed => Some("The scheduler reclaimed this allocation.".into()),
                Status::Running
                | Status::Pending
                | Status::Completed
                | Status::Failed
                | Status::Cancelled => None,
            });
        }
        Elapsed => timing(ui, p, r, j, s, mono(mono_size)),
        Id | Name | User | Partition | Nodes | Resources | Gpu | Memory | Priority | Started => {
            let mut color = p.secondary;
            let mut font = mono(mono_size);
            let value = match c {
                Id => format!("#{}", j.id),
                Name => {
                    font = medium(if l.height >= 48. { 14. } else { 12.5 });
                    color = p.text;
                    if l.height >= 48.
                        && let Some(a) = placement
                        && let Some(peer) = a.peers.first()
                    {
                        if peer_link(ui, p, r, a, peer) {
                            return Some(peer.clone());
                        }
                        r = r.translate(vec2(0., -9.));
                    }
                    j.name.clone()
                }
                User => {
                    font = regular(if l.tight { 12. } else { 13. });
                    j.user.clone()
                }
                Partition => j.partition.clone(),
                Nodes => {
                    if let Some(a) = placement {
                        tip = Some(format!("Assigned cards  {}", a.devices.join(", ")));
                        if a.devices.len() > 1 {
                            format!("{} +{}", a.devices[0], a.devices.len() - 1)
                        } else {
                            a.devices[0].clone()
                        }
                    } else {
                        node_list(&j.nodes)
                    }
                }
                Resources => {
                    color = p.text;
                    j.cpus.to_string()
                }
                Gpu => {
                    let model = j.gpu_type.as_deref().unwrap_or("GPU");
                    if let Some(n) = model.strip_prefix("shard:") {
                        format!("{n} shards")
                    } else if j.gpus == 0 {
                        "—".into()
                    } else if j.gpus == 1 && j.gpu_type.is_some() {
                        model.to_owned()
                    } else {
                        format!("{} × {model}", j.gpus)
                    }
                }
                Memory => format!("{} GB", j.memory_gb),
                Priority => j.priority.to_string(),
                Started => match j.started_at.and_then(|at| start_time(at, s.utc)) {
                    Some((value, detail)) => {
                        tip = Some(detail);
                        value
                    }
                    None => "—".into(),
                },
                State | Elapsed => unreachable!(),
            };
            if fit(ui, r, &value, font, color, align_right(c)) && tip.is_none() {
                tip = Some(value);
            }
        }
    }
    if let Some(t) = tip {
        ui.interact(
            ui.max_rect(),
            ui.scope_id().with("cell-tip"),
            Sense::hover(),
        )
        .on_hover_text(t);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use purr_top::client::{MockPurrClient, PurrClient};

    #[tokio::test]
    async fn menu_and_inline_actions_share_order_permissions_and_target() -> anyhow::Result<()> {
        let mut job = MockPurrClient::default().get_job("48223").await?.record;
        let mut queue = Queue::new(crate::Mode::Cli);
        let available = queue.available_actions(&job);
        assert_eq!(
            available.iter().map(|a| a.1).collect::<Vec<_>>(),
            ["Inspect", "Clone to submit", "Rerun", "Cancel job"]
        );
        let actions: Vec<_> = available.iter().map(|a| (a.2)(job.id.clone())).collect();
        assert!(matches!(actions.as_slice(),
            [Action::Inspect(i), Action::Clone(c), Action::Rerun(r), Action::AskCancel(a)]
            if [i, c, r, a].into_iter().all(|id| id == &job.id)));
        job.state = JobState::Completed;
        assert_eq!(queue.available_actions(&job).len(), 3);
        job.state = JobState::Running;
        queue.busy = true;
        assert_eq!(queue.available_actions(&job).len(), 1);
        queue.busy = false;
        queue.mode = crate::Mode::Http;
        assert_eq!(queue.available_actions(&job).len(), 1);
        Ok(())
    }

    #[test]
    fn compact_node_names_only_combine_contiguous_ranges() {
        assert_eq!(node_list(&["n01".into(), "n02".into()]), "n[01–02]");
        assert_eq!(node_list(&["n1".into(), "n3".into()]), "n1, n3");
    }

    #[test]
    fn start_times_use_the_selected_zone_and_preserve_the_date_in_details() {
        assert_eq!(
            start_time(3723, true),
            Some(("01:02".into(), "1970-01-01 01:02:03 UTC".into()))
        );
        let local = chrono::DateTime::from_timestamp(3723, 0)
            .unwrap()
            .with_timezone(&chrono::Local);
        assert_eq!(
            start_time(3723, false).unwrap().0,
            local.format("%H:%M").to_string()
        );
        assert_eq!(start_time(i64::MAX, true), None);
    }

    #[test]
    fn compact_preserves_columns_and_action_space_at_both_precisions() {
        let mut s = Settings::default();
        s.preset(Density::Compact);
        let layout = Layout::new(1240., &s, false);
        assert_eq!(layout.columns.len(), Column::ALL.len());
        assert_eq!(layout.width, 1240.);
        assert!(layout.always);
        s.show_seconds = true;
        s.utc = true;
        assert_eq!(layout.columns, Layout::new(1240., &s, false).columns);
        assert!(Layout::new(900., &s, false).width > 900.);
        let narrow = Layout::new(480., &s, true);
        assert_eq!(narrow.width, 480.);
        for key in [Column::Name, Column::Id, Column::State] {
            assert!(narrow.columns.iter().any(|&(col, _)| col == key));
        }
    }

    #[tokio::test]
    async fn timing_tracks_and_guides_are_independent_at_every_density() {
        use egui::{CentralPanel, Context, Frame, RawInput, Shape};
        let mut job = MockPurrClient::default()
            .get_job("48223")
            .await
            .unwrap()
            .record;
        job.elapsed_secs = 3723;
        job.time_limit_secs = 360_004;
        assert_eq!(time_pair(&job, false), ("01:02".into(), "100:00".into()));
        let mut queue = Queue::new(crate::Mode::Mock);
        queue.replace(
            crate::backend::Snapshot {
                jobs: vec![job.clone()],
                ..Default::default()
            }
            .into(),
        );
        let ctx = Context::default();
        theme::fonts(&ctx);
        for density in [Density::Spacious, Density::Standard, Density::Compact] {
            let mut s = Settings {
                show_seconds: true,
                reduced_motion: true,
                ..Settings::default()
            };
            s.preset(density);
            for (bars, guides) in [(true, false), (false, true)] {
                s.progress_bars = bars;
                s.row_guides = guides;
                let input = RawInput {
                    screen_rect: Some(area(0., 0., 1240., 300.)),
                    ..Default::default()
                };
                let frame = crate::ui::test_frame(&ctx, input, |ui| {
                    CentralPanel::default().frame(Frame::NONE).show(ui, |ui| {
                        queue.table(ui, Palette::new(false), &s);
                    });
                });
                let mut reading = None;
                let mut track = None;
                let mut guide = false;
                for item in frame.shapes {
                    match item.shape {
                        Shape::Text(text) if text.galley.text() == "01:02:03 / 100:00:04" => {
                            assert!(!text.galley.elided);
                            reading = Some(text.pos);
                        }
                        Shape::Rect(r) if r.rect.height() == 2. && r.rect.width() > 80. => {
                            track = Some(r.rect)
                        }
                        Shape::LineSegment { points: [a, b], .. } if b.x - a.x > 1000. => {
                            guide = true
                        }
                        _ => {}
                    }
                }
                let reading = reading.expect("visible elapsed and limit");
                assert_eq!((track.is_some(), guide), (bars, guides));
                if let Some(track) = track {
                    assert!((track.left() - reading.x).abs() <= 1.);
                    assert!(track.top() > reading.y);
                }
            }
        }
        job.state = JobState::Pending;
        job.time_limit_secs = 0;
        assert_eq!(time_pair(&job, true), ("—".into(), "—".into()));
    }
}
