use super::*;
use crate::{Mode, backend::Snapshot};
use egui::{
    Align, Frame, Id, Layout, Margin, Popup, PopupCloseBehavior, ScrollArea, TextEdit, UiBuilder,
};
use purr_top::{
    model::*,
    templates::{Density, Settings},
};
use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
use theme::{metric, mono, regular};

// GUARDRAIL-ALLOW(DESIGN-BOOL-STATE-MATRIX): owner=desktop reason=Sort direction, focus and drawer visibility vary independently.
pub(crate) struct Queue {
    pub(crate) data: Arc<Snapshot>,
    pub(crate) selected: Option<String>,
    pub(crate) visible: Vec<usize>,
    order: super::index::RowOrder,
    cursor: Cell<Option<Location>>,
    held_cards: usize,
    borrowed_cards: usize,
    pub(super) cards: BTreeMap<String, super::table::Placement>,
    pub(super) sort: Column,
    pub(super) descending: bool,
    pub(crate) reveal: bool,
    pub(crate) filter: JobFilter,
    cancellation: Option<Cancellation>,
    pub(crate) offline: Option<String>,
    pub(crate) drawer_open: bool,
    pub(crate) busy: bool,
    pub(crate) mode: Mode,
    pub(crate) focus: bool,
    pub(crate) instant: bool,
    counts: [usize; 8],
    guests: usize,
    active: usize,
    partitions: BTreeSet<String>,
    cpus: u64,
    reclaimed: BTreeMap<String, i64>,
}

pub(crate) const COMMAND_HEIGHT: f32 = 52.;
pub(crate) const SEARCH: &str = "job-search";

#[derive(Clone, Copy, Default)]
struct Location {
    visible: Option<usize>,
    record: Option<usize>,
}

struct Cancellation {
    job_id: String,
    submitted_at: i64,
}

impl Cancellation {
    fn matches(&self, job: &JobRecord) -> bool {
        job.id == self.job_id && job.submitted_at == self.submitted_at && job.state.is_active()
    }
}

fn density_label(density: Density) -> (&'static str, Icon) {
    match density {
        Density::Spacious => ("Spacious", Icon::Spacious),
        Density::Standard => ("Standard", Icon::Standard),
        Density::Compact => ("Compact", Icon::Compact),
    }
}

impl Queue {
    pub(crate) fn new(mode: Mode) -> Self {
        Self {
            data: Arc::default(),
            selected: None,
            visible: vec![],
            order: Default::default(),
            cursor: Cell::new(None),
            held_cards: 0,
            borrowed_cards: 0,
            cards: BTreeMap::new(),
            sort: Column::Id,
            descending: true,
            reveal: false,
            filter: JobFilter::default(),
            cancellation: None,
            offline: None,
            drawer_open: false,
            busy: false,
            mode,
            focus: false,
            instant: false,
            counts: [0; 8],
            guests: 0,
            active: 0,
            partitions: BTreeSet::new(),
            cpus: 0,
            reclaimed: BTreeMap::new(),
        }
    }

    // A displaced guest may requeue before the next poll. Count each affected job once.
    pub(crate) fn note_reclaim(&mut self, id: String, at: i64) {
        let seen = self.reclaimed.entry(id).or_insert(at);
        *seen = (*seen).max(at);
    }

    pub(crate) fn replace(&mut self, snap: Arc<Snapshot>) {
        if self
            .cancellation
            .as_ref()
            .is_some_and(|request| !snap.jobs.iter().any(|job| request.matches(job)))
        {
            self.cancellation = None;
        }
        self.order.invalidate_changed(&self.data.jobs, &snap.jobs);
        self.cards = super::table::assignments(&snap.gpus);
        self.held_cards = 0;
        self.borrowed_cards = 0;
        for card in &snap.gpus {
            self.held_cards += usize::from(card.owner_job.is_some() || card.guest_job.is_some());
            self.borrowed_cards += usize::from(card.guest_job.is_some());
        }
        self.data = snap;
        self.offline = None;
        self.cpus = 0;
        self.guests = 0;
        self.active = 0;

        self.partitions.clear();
        let day = chrono::Utc::now().timestamp() - 86400;
        self.reclaimed.retain(|_, at| *at >= day);
        for j in &self.data.jobs {
            if !self.partitions.contains(&j.partition) {
                self.partitions.insert(j.partition.clone());
            }
            if j.state == JobState::Running {
                self.active += 1;
                self.guests += usize::from(j.status() == Status::Guest);
                self.cpus += u64::from(j.cpus);
            }
            if j.state == JobState::Reclaimed {
                let at = j
                    .started_at
                    .unwrap_or(j.submitted_at)
                    .saturating_add(j.elapsed_secs.min(i64::MAX as u64) as i64);
                if at >= day {
                    self.reclaimed.entry(j.id.clone()).or_insert(at);
                }
            }
        }
        self.reindex(false);
    }

    pub(crate) fn reindex(&mut self, reset: bool) {
        self.cursor.set(None);
        let jobs = &self.data.jobs;
        self.visible.clear();
        let order = self.order.indices(jobs, self.sort, self.descending);
        // Scope counts describe the current search and partition before applying states.
        self.counts.fill(0);
        let query = JobFilter {
            search: self.filter.search.clone(),
            partition: self.filter.partition.clone(),
            ..Default::default()
        };
        for &i in order {
            let j = &jobs[i];
            if query.matches(j) {
                self.counts[j.status() as usize] += 1;
                if self.filter.states.is_empty() || self.filter.states.contains(&j.status()) {
                    self.visible.push(i)
                }
            }
        }
        if reset {
            self.reveal = true;
            self.cancellation = None;
            if !self.drawer_open && self.selected_index().is_none() {
                self.selected = None;
            }
        }
    }

    pub(crate) fn select(&mut self, id: String) {
        self.selected = Some(id);
        self.cursor.set(None);
    }

    // Cache both kinds of miss. A job hidden by a filter can remain open,
    // and a job that has left recent history may have neither position.
    fn location(&self) -> Location {
        let Some(id) = self.selected.as_ref() else {
            return Location::default();
        };
        if let Some(position) = self.cursor.get() {
            return position;
        }
        let visible = self
            .visible
            .iter()
            .position(|&i| self.data.jobs[i].id == *id);
        let record = visible
            .map(|at| self.visible[at])
            .or_else(|| self.data.jobs.iter().position(|j| &j.id == id));
        let position = Location { visible, record };
        self.cursor.set(Some(position));
        position
    }

    pub(crate) fn selected_index(&self) -> Option<usize> {
        self.location().visible
    }

    pub(crate) fn selected_job(&self) -> Option<&JobRecord> {
        self.location().record.map(|index| &self.data.jobs[index])
    }
    pub(crate) fn navigate(&mut self, down: bool) -> bool {
        if self.visible.is_empty() {
            return false;
        }
        let i = match self.selected_index() {
            Some(i) if down => (i + 1).min(self.visible.len() - 1),
            Some(i) => i.saturating_sub(1),
            None if down => 0,
            None => self.visible.len() - 1,
        };
        let id = &self.data.jobs[self.visible[i]].id;
        if self.selected.as_ref() == Some(id) {
            return false;
        }
        self.selected = Some(id.clone());
        self.cursor.set(Some(Location {
            visible: Some(i),
            record: Some(self.visible[i]),
        }));
        self.cancellation = None;
        self.reveal = true;
        true
    }

    pub(crate) fn ask_cancel(&mut self, job_id: String) -> bool {
        self.cancellation = self
            .data
            .jobs
            .iter()
            .find(|job| job.id == job_id && job.state.is_active())
            .map(|job| Cancellation {
                job_id,
                submitted_at: job.submitted_at,
            });
        self.cancellation.is_some()
    }

    pub(crate) fn is_confirming(&self, job: &JobRecord) -> bool {
        self.cancellation
            .as_ref()
            .is_some_and(|request| request.matches(job))
    }

    pub(crate) fn confirm_cancel(&mut self, job_id: &str) -> bool {
        self.cancellation.take().is_some_and(|request| {
            request.job_id == job_id && self.data.jobs.iter().any(|job| request.matches(job))
        })
    }

    pub(crate) fn dismiss_cancellation(&mut self) -> bool {
        self.cancellation.take().is_some()
    }

    pub(crate) fn show(&mut self, ui: &mut Ui, p: Palette, s: &mut Settings) -> Option<Action> {
        let r = ui.max_rect();
        let original = self.filter.clone();
        let mut action = self.header(ui, p, s, r.width());
        let w = r.width() - if self.drawer_open { 420. } else { 0. };
        let mut y = COMMAND_HEIGHT;
        if let Some(reason) = &self.offline {
            let banner = area(0., y, w, 36.);
            ui.painter()
                .rect_filled(banner, 0., p.tint(Status::Reclaimed));
            let msg = format!("Offline · Reconnecting…   {reason}");
            let clip = area(16., y, w - 120., 36.);
            fit(ui, clip, &msg, medium(12.), p.ink(Status::Reclaimed), false);
            ui.interact(clip, Id::new("offline"), Sense::hover())
                .on_hover_text(reason);
            if control(
                ui,
                p,
                area(w - 86., y + 4., 72., 28.),
                None,
                "Retry",
                Kind::Quiet,
            )
            .clicked()
            {
                action = Some(Action::Refresh)
            }
            y += 36.;
        }
        y += self.filters(ui, p, s, w, y);
        if self.filter != original {
            self.reindex(true)
        }
        let height = ui.ctx().animate_bool_with_time_and_easing(
            Id::new("gpu-height"),
            s.gpu_strip,
            if s.reduced_motion || self.instant {
                0.
            } else {
                0.18
            },
            egui::emath::easing::cubic_out,
        ) * 112.;
        if height > 0.5 {
            if let Some(a) = self.gpus(ui, p, s, area(0., y, w, height)) {
                self.reveal = true;
                action = Some(a);
            }
            y += height
        }
        let bottom = r.bottom() - 32.;
        let bounds = area(0., y, w, (bottom - y).max(1.));
        let mut body = ui.new_child(UiBuilder::new().id_salt("table-region").max_rect(bounds));
        body.set_clip_rect(bounds);
        if let Some(a) = self.table(&mut body, p, s) {
            action = Some(a)
        }
        if let Some(a) = self.footer(ui, p, s, w, bottom) {
            action = Some(a)
        }
        action
    }

    fn cpu(&self) -> String {
        format!(
            "{} / {} CPUs",
            self.cpus,
            self.data
                .cpus
                .map(|v| v.to_string())
                .unwrap_or_else(|| "—".into())
        )
    }

    fn header(&mut self, ui: &mut Ui, p: Palette, s: &mut Settings, w: f32) -> Option<Action> {
        let mut action = None;
        let x = if cfg!(target_os = "macos") { 86. } else { 20. };
        let paint = ui.painter().clone();
        paint.rect_filled(area(0., 0., w, COMMAND_HEIGHT), 0., p.bar);
        if cfg!(target_os = "macos")
            && ui
                .interact(
                    area(0., 0., x + 260., COMMAND_HEIGHT),
                    Id::new("title-drag"),
                    Sense::drag(),
                )
                .drag_started()
        {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        Icon::Cat.paint(&paint, area(x, 12., 28., 28.), p.accent);
        paint.text(
            pos2(x + 37., 26.),
            Align2::LEFT_CENTER,
            "purr-top",
            semibold(15.),
            p.text,
        );
        paint.line_segment(
            [pos2(x + 112., 33.), pos2(x + 117., 19.)],
            (1., p.border_strong),
        );
        let state = if self.offline.is_some() {
            Status::Reclaimed
        } else if self.data.synced.is_none() {
            Status::Pending
        } else {
            Status::Running
        };
        let (label, hint) = match self.mode {
            Mode::Mock => ("Mock cluster", "Simulated jobs. No commands are executed."),
            Mode::Cli => ("CLI", "Using the local purr executable."),
            Mode::Http => ("HTTP · Read only", "Use CLI for job actions and logs."),
        };
        paint.circle_filled(pos2(x + 134., 26.), 3., p.status(state));
        paint.text(
            pos2(x + 144., 26.),
            Align2::LEFT_CENTER,
            label,
            regular(13.),
            p.secondary,
        );
        ui.interact(
            area(x + 122., 9., 132., 34.),
            Id::new("backend"),
            Sense::hover(),
        )
        .on_hover_text(hint);

        let end = w - 20.;
        let gpu_x = end - 370.;
        let telemetry = s.telemetry && w >= 1050.;
        let limit = if telemetry { gpu_x - 144. } else { gpu_x };
        if telemetry {
            paint.text(
                pos2(gpu_x - 137., 26.),
                Align2::LEFT_CENTER,
                "CPU",
                medium(12.),
                p.secondary,
            );
            let total = self
                .data
                .cpus
                .map(|c| c.to_string())
                .unwrap_or_else(|| "—".into());
            fit(
                ui,
                area(gpu_x - 100., 10., 85., 32.),
                &format!("{}/{total}", self.cpus),
                metric(),
                p.text,
                true,
            );
            paint.vline(gpu_x - 6., 18.0..=34., (1., p.border_subtle));
        }
        let left = x + 266.;
        let search_w = (limit - left - 20.).clamp(168., 372.);
        let search_x = (w * 0.5 - search_w * 0.5).clamp(left, (limit - search_w - 12.).max(left));
        self.search(ui, p, area(search_x, 10., search_w, 32.));
        self.capacity(ui, p, s, area(gpu_x, 8., 198., 36.));
        paint.vline(end - 160., 17.0..=35., (1., p.border_subtle));
        if control(
            ui,
            p,
            area(end - 154., 8., 36., 36.),
            Some(Icon::Settings),
            "",
            Kind::Quiet,
        )
        .on_hover_text(if cfg!(target_os = "macos") {
            "Settings   ⌘,"
        } else {
            "Settings   Ctrl+,"
        })
        .clicked()
        {
            action = Some(Action::Settings);
        }
        let submit = area(end - 110., 10., 110., 32.);
        if self.mode == Mode::Http {
            paint.text(
                submit.center(),
                Align2::CENTER_CENTER,
                "Read only",
                medium(12.5),
                p.secondary,
            );
        } else if control(ui, p, submit, Some(Icon::Plus), "Submit job", Kind::Primary)
            .on_hover_text("New job   N")
            .clicked()
        {
            action = Some(Action::New);
        }
        action
    }

    fn capacity(&self, ui: &mut Ui, p: Palette, s: &mut Settings, r: Rect) {
        let hit = ui
            .interact(r, Id::new("show-cards"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        if hit.clicked() {
            s.gpu_strip = !s.gpu_strip;
        }
        let paint = ui.painter();
        if hit.hovered() || hit.has_focus() || s.gpu_strip {
            paint.rect_filled(r, 5., p.tag);
        }
        let cards = &self.data.gpus;
        let n = cards.len();
        let held = self.held_cards;
        let guests = self.borrowed_cards;
        let x = r.left();
        let y = r.center().y;
        paint.text(
            pos2(x + 10., y),
            Align2::LEFT_CENTER,
            "GPU",
            medium(12.),
            p.secondary,
        );
        let count = if self.data.gpu_error.is_some() || self.data.synced.is_none() {
            "—".into()
        } else {
            format!("{held}/{n}")
        };
        let mut detail = None;
        let meter = area(x + 46., y - 9., 82., 18.);
        if (1..=16).contains(&n) {
            let gaps = cards
                .windows(2)
                .filter(|pair| pair[0].node != pair[1].node)
                .count();
            let group_space = if n > 10 { 1.5 } else { 3. };
            let pitch = ((meter.width() - gaps as f32 * group_space) / n as f32).min(11.);
            let mut left = meter.center().x - (n as f32 * pitch + gaps as f32 * group_space) * 0.5;
            for (i, c) in cards.iter().enumerate() {
                if i > 0 && cards[i - 1].node != c.node {
                    left += group_space;
                }
                let mark = area(
                    left + 1.,
                    meter.top(),
                    (pitch - 2.).max(1.5),
                    meter.height(),
                );
                let busy = c.owner_job.is_some() || c.guest_job.is_some();
                let active = self.selected.as_ref().is_some_and(|id| {
                    c.owner_job.as_ref() == Some(id) || c.guest_job.as_ref() == Some(id)
                });
                paint.rect_filled(
                    mark,
                    1.,
                    if busy {
                        p.border_strong
                    } else {
                        p.border_subtle
                    },
                );
                if c.measured {
                    // A shared card is a single budget. Fill from the baseline, owner first.
                    let mut base = mark.bottom();
                    for (load, status) in [
                        (c.owner_util_pct, Status::Running),
                        (c.guest_util_pct, Status::Guest),
                    ] {
                        let v = if s.reduced_motion {
                            load
                        } else {
                            ui.ctx().animate_value_with_time(
                                Id::new(("util", &c.node, c.index, status)),
                                load,
                                0.20,
                            )
                        };
                        let h = ((v / 100.) * mark.height()).round().min(base - mark.top());
                        if h > 0. {
                            base -= h;
                            paint.rect_filled(
                                area(mark.left(), base, mark.width(), h),
                                0.8,
                                p.status(status),
                            );
                        }
                    }
                } else if busy {
                    paint.rect_filled(area(mark.left(), y - 1., mark.width(), 2.), 0., p.secondary);
                }
                let over = hit
                    .hover_pos()
                    .is_some_and(|pos| pos.x >= left && pos.x < left + pitch);
                if active || over {
                    paint.hline(mark.x_range(), mark.bottom() + 3., (1.5, p.accent));
                }
                if over {
                    let device = format!("{}:{}   {}", c.node, c.index, c.model);
                    let usage = if c.measured {
                        format!(
                            "{:.0}% owner  ·  {:.0}% guest",
                            c.owner_util_pct, c.guest_util_pct
                        )
                    } else {
                        "No utilization sample".into()
                    };
                    let mut lines = vec![device, usage];
                    if let Some(job) = &c.owner_job {
                        lines.push(format!("Owner  #{job}"));
                    }
                    if let Some(job) = &c.guest_job {
                        lines.push(format!("Guest  #{job}"));
                    }
                    detail = Some(lines.join("\n"));
                }
                left += pitch;
            }
        } else if n > 0 {
            track(
                ui,
                area(meter.left(), y - 3., meter.width(), 6.),
                p,
                (held - guests) as f32 / n as f32,
                guests as f32 / n as f32,
                p.status(Status::Running),
            );
        } else {
            paint.hline(meter.x_range(), y, (2., p.border_strong));
        }
        fit(
            ui,
            area(x + 133., r.top(), 38., r.height()),
            &count,
            mono(if count.len() > 5 { 10. } else { 12.5 }),
            p.text,
            true,
        );
        if s.gpu_strip { Icon::Up } else { Icon::Down }.paint(
            paint,
            area(r.right() - 22., y - 7., 14., 14.),
            p.secondary,
        );
        hit.widget_info(|| {
            WidgetInfo::selected(
                WidgetType::Checkbox,
                true,
                s.gpu_strip,
                "GPU owners and guests",
            )
        });
        hit.on_hover_text(self.data.gpu_error.clone().or(detail).unwrap_or_else(||format!("{held} of {n} GPUs allocated, {guests} shared with guests.\nShow owners and guests   G")));
    }

    fn search(&mut self, ui: &mut Ui, p: Palette, search: Rect) {
        let painter = ui.painter().clone();
        let search_w = search.width();
        let top = search.top() - 1.;
        let cy = search.center().y;
        let id = Id::new(SEARCH);
        if self.focus {
            ui.memory_mut(|m| m.request_focus(id));
            self.focus = false;
        }
        let focus = ui.memory(|m| m.has_focus(id));
        painter.rect(
            search,
            6.,
            p.canvas,
            (1., if focus { p.accent } else { p.border_strong }),
            StrokeKind::Inside,
        );
        Icon::Search.paint(
            &painter,
            area(search.left() + 10., cy - 8., 16., 16.),
            p.muted,
        );
        let has_query = !self.filter.search.is_empty();
        let right = if focus && !has_query { 8. } else { 32. };
        let field = Rect::from_min_max(
            pos2(search.left() + 35., top + 5.),
            pos2(search.right() - right, top + 29.),
        );
        ui.put(
            field,
            TextEdit::singleline(&mut self.filter.search)
                .id(id)
                .frame(false)
                .margin(egui::Margin::ZERO)
                .vertical_align(Align::Center)
                .font(regular(12.5))
                .hint_text(if search_w >= 254. {
                    "Search jobs, users or nodes…"
                } else {
                    "Search jobs…"
                })
                .desired_width(field.width()),
        );
        if has_query {
            if control(
                ui,
                p,
                area(search.right() - 30., cy - 13., 26., 26.),
                Some(Icon::Close),
                "",
                Kind::Quiet,
            )
            .on_hover_text("Clear search")
            .clicked()
            {
                self.filter.search.clear()
            }
        } else if !focus {
            let key = area(search.right() - 28., cy - 10., 19., 20.);
            painter.rect(
                key,
                4.,
                p.tag,
                (1., p.metadata.gamma_multiply(0.45)),
                StrokeKind::Inside,
            );
            painter.text(
                key.center(),
                Align2::CENTER_CENTER,
                "/",
                mono(11.),
                p.secondary,
            );
        }
        if ui
            .interact(search, Id::new("search-background"), Sense::hover())
            .contains_pointer()
            && ui.input(|i| i.pointer.primary_clicked())
            && !field.contains(ui.input(|i| i.pointer.hover_pos().unwrap_or_default()))
        {
            self.focus = true
        }
    }

    fn scope_options(quick: bool) -> &'static [(&'static str, &'static [Status])] {
        use Status::*;
        if quick {
            &[
                ("All jobs", &[]),
                ("Running", &[Running]),
                ("Pending", &[Pending]),
                ("Guest", &[Guest]),
                ("Reclaimed", &[Reclaimed]),
                ("Failed", &[Failed]),
                ("Completed", &[Completed]),
            ]
        } else {
            &[
                ("All jobs", &[]),
                ("Active", &[Running, Guest]),
                ("Pending", &[Pending]),
                (
                    "History",
                    &[Completed, Cancelled, Failed, Preempted, Reclaimed],
                ),
            ]
        }
    }

    fn scope_selected(&self, states: &[Status]) -> bool {
        states.len() == self.filter.states.len()
            && states.iter().all(|s| self.filter.states.contains(s))
    }

    fn scopes(&mut self, ui: &mut Ui, p: Palette, s: &Settings, r: Rect) {
        let scopes = Self::scope_options(s.quick_filters);
        let paint = ui.painter().clone();
        let concise = r.width() < 392.;
        let compact = s.quick_filters;
        let font = if compact { medium(12.5) } else { medium(13.) };
        // Count widths stay stable as jobs move between scopes.
        let digits = self.data.jobs.len().to_string().len().max(2) as f32;
        let count_width = if concise { 0. } else { digits * 7.4 + 6. };
        let mut x = r.left() - 4.;
        let mut segments = Vec::with_capacity(7);
        let mut total_width = 0.;
        for &(name, states) in scopes {
            let count: usize = if states.is_empty() {
                self.counts.iter().sum()
            } else {
                states.iter().map(|&k| self.counts[k as usize]).sum()
            };
            let on = if compact && !states.is_empty() {
                self.filter.states.contains(&states[0])
            } else {
                self.scope_selected(states)
            };
            let galley = paint.layout_no_wrap(
                name.into(),
                font.clone(),
                if on { p.text } else { p.secondary },
            );
            let w = galley.size().x
                + count_width
                + if concise {
                    14.
                } else if compact {
                    18.
                } else {
                    25.
                };
            let step = w + if compact { 4. } else { 0. };
            if x + total_width + step > r.right() {
                break;
            }
            segments.push((name, states, count, on, galley, w));
            total_width += step;
        }
        let band = area(x - 3., r.center().y - 17., total_width + 6., 34.);
        if !compact {
            paint.rect(
                band,
                8.,
                p.canvas,
                (1., p.border_subtle),
                StrokeKind::Inside,
            );
        }
        for (name, states, count, selected, galley, w) in segments {
            let cy = r.center().y;
            let tab = area(x, cy - 14., w, 28.);
            let hit = ui
                .interact(tab, Id::new(("scope", name)), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            hit.widget_info(|| {
                WidgetInfo::selected(WidgetType::SelectableLabel, true, selected, name)
            });
            if selected || hit.hovered() || hit.has_focus() {
                paint.rect_filled(tab, 5., if selected { p.selected } else { p.hover });
            }
            if selected && !compact {
                paint.hline(
                    tab.left() + 5.0..=tab.right() - 5.,
                    tab.top() + 0.5,
                    (1., p.border_strong.gamma_multiply(0.65)),
                );
            }
            if hit.has_focus() {
                paint.rect_stroke(tab, 5., (1., p.accent), StrokeKind::Inside);
            }
            let pad = if concise {
                7.
            } else if compact {
                9.
            } else {
                12.
            };
            paint.galley(pos2(x + pad, cy - galley.size().y / 2.), galley, p.text);
            if !concise {
                paint.text(
                    pos2(tab.right() - pad, cy),
                    Align2::RIGHT_CENTER,
                    count,
                    mono(11.5),
                    if selected { p.accent_text } else { p.muted },
                );
            }
            if hit.clicked() {
                if compact && !states.is_empty() {
                    self.filter.states.toggle(states[0]);
                } else {
                    self.filter.states = states.iter().copied().collect();
                }
            }
            if matches!(name, "Active" | "Running") {
                hit.on_hover_text(if compact {
                    "Guests have a separate filter in this view."
                } else {
                    "Includes guests running on lent GPUs."
                });
            }
            x += w + if compact { 4. } else { 0. };
        }
    }

    fn filters(&mut self, ui: &mut Ui, p: Palette, s: &mut Settings, w: f32, y: f32) -> f32 {
        let h = if s.density == Density::Compact {
            40.
        } else {
            48.
        };
        let margin = if w < 740. { 12. } else { 20. };
        let cy = y + h / 2.;
        let top = cy - 15.;
        let tight = w < 760.;
        let painter = ui.painter().clone();
        painter.rect_filled(area(0., y, w, h), 0., p.bar);
        painter.hline(0.0..=w, y + h - 0.5, (1., p.border_subtle));
        let view_x = w - margin - 66.;
        let scope = !s.quick_filters
            && Self::scope_options(false)
                .iter()
                .any(|(_, states)| self.scope_selected(states));
        let custom = !self.filter.states.is_empty() && !scope;
        let filter_x = view_x - if custom { 117. } else { 96. };
        let partition_x = filter_x - if tight { 0. } else { 152. };
        self.scopes(
            ui,
            p,
            s,
            area(margin + 2., y, partition_x - margin - 18., h),
        );
        let view = control(
            ui,
            p,
            area(view_x, top, 74., 30.),
            Some(Icon::View),
            "View",
            Kind::Quiet,
        );
        view_popup(ui, p, s, &view);
        painter.vline(view_x - 7., cy - 8.0..=cy + 8., (1., p.border_subtle));
        let filtered = custom || self.filter.partition.is_some();
        let label = if custom {
            format!("Filter  {}", self.filter.states.len())
        } else {
            "Filter".to_owned()
        };
        let filters = control(
            ui,
            p,
            area(filter_x, top, view_x - filter_x - 14., 30.),
            Some(Icon::Filter),
            &label,
            if filtered { Kind::Soft } else { Kind::Quiet },
        );
        Popup::from_toggle_button_response(&filters)
            .frame(Frame::popup(ui.style()).inner_margin(12))
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_width(216.);
                ui.spacing_mut().item_spacing = vec2(8., 2.);
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Job states").font(semibold(13.)));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.link("Reset filters").clicked() {
                            self.filter = JobFilter::default();
                            ui.close();
                        }
                    });
                });
                ui.separator();
                for status in Status::ALL {
                    let on = self.filter.states.contains(&status);
                    let (row, hit) = ui.allocate_exact_size(vec2(216., 30.), Sense::click());
                    hit.widget_info(|| {
                        WidgetInfo::selected(WidgetType::Checkbox, true, on, status.label())
                    });
                    let paint = ui.painter();
                    if hit.hovered() || hit.has_focus() || on {
                        paint.rect_filled(row, 5., if on { p.selected } else { p.hover });
                    }
                    let cy = row.center().y;
                    state_mark(ui, p, status, pos2(row.left() + 12., cy), 14.);
                    paint.text(
                        pos2(row.left() + 32., cy),
                        Align2::LEFT_CENTER,
                        status.label(),
                        medium(12.5),
                        p.text,
                    );
                    paint.text(
                        pos2(row.right() - 38., cy),
                        Align2::RIGHT_CENTER,
                        self.counts[status as usize],
                        mono(12.),
                        p.secondary,
                    );
                    if on {
                        Icon::Check.paint(
                            paint,
                            area(row.right() - 25., cy - 8., 16., 16.),
                            p.accent_text,
                        );
                    }
                    if hit.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        self.filter.states.toggle(status);
                    }
                }
                if tight {
                    ui.separator();
                    self.partitions(ui)
                }
            });

        if !tight {
            let part = self.filter.partition.as_deref().unwrap_or("All partitions");
            let r = area(partition_x, top, 148., 30.);
            let b = ui
                .interact(r, Id::new("partition-list"), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            if b.hovered() || b.has_focus() {
                painter.rect_filled(r, 5., p.hover);
            }
            Icon::Server.paint(&painter, area(r.left() + 9., cy - 7., 14., 14.), p.muted);
            fit(
                ui,
                area(r.left() + 31., top, 93., 30.),
                part,
                medium(12.5),
                if self.filter.partition.is_some() {
                    p.text
                } else {
                    p.secondary
                },
                false,
            );
            Icon::Down.paint(&painter, area(r.right() - 22., cy - 7., 14., 14.), p.muted);
            Popup::menu(&b.on_hover_text(part)).show(|ui| self.partitions(ui));
        }
        h
    }

    fn footer(&self, ui: &mut Ui, p: Palette, s: &mut Settings, w: f32, y: f32) -> Option<Action> {
        let paint = ui.painter().clone();
        let mut action = None;
        let cy = y + 16.;
        paint.rect_filled(area(0., y, w, 32.), 0., p.bar);
        paint.hline(0.0..=w, y + 0.5, (1., p.border_subtle));
        let age = self.data.synced.map(|t| {
            let elapsed = t.elapsed();
            let next = std::time::Duration::from_secs((elapsed.as_secs() + 1).max(2));
            ui.ctx().request_repaint_after(next - elapsed);
            elapsed.as_secs()
        });
        let text = match age {
            Some(t) if t > 1 => format!("Synced {t}s ago"),
            Some(_) => "Synced".into(),
            None if self.offline.is_some() => "Offline".into(),
            _ => "Connecting…".into(),
        };
        let refresh = area(12., y + 3., if text.len() > 10 { 142. } else { 104. }, 26.);
        if control(ui, p, refresh, Some(Icon::Refresh), &text, Kind::Quiet)
            .on_hover_text("Refresh now   R")
            .clicked()
        {
            action = Some(Action::Refresh)
        }
        let (name, icon) = density_label(s.density);
        let narrow = w < 600.;
        let right = if narrow { w - 92. } else { w - 236. };
        let density = control(
            ui,
            p,
            area(right, y + 3., if narrow { 36. } else { 110. }, 26.),
            Some(icon),
            if narrow { "" } else { name },
            Kind::Quiet,
        )
        .on_hover_text("Change table layout");
        view_popup(ui, p, s, &density);
        let help = control(
            ui,
            p,
            area(
                if narrow { w - 52. } else { w - 123. },
                y + 3.,
                if narrow { 36. } else { 112. },
                26.,
            ),
            Some(Icon::Keyboard),
            if narrow { "" } else { "Shortcuts" },
            Kind::Quiet,
        );
        if help.on_hover_text("Keyboard shortcuts").clicked() {
            action = Some(Action::Help);
        }
        let x = refresh.right() + 12.;
        let available = right - x - 12.;
        paint.vline(x - 4., cy - 6.0..=cy + 6., (1., p.border_strong));
        let mut info = if self.filter != JobFilter::default() {
            format!("{} of {} jobs", self.visible.len(), self.data.jobs.len())
        } else if s.telemetry && ui.ctx().content_rect().width() >= 1050. {
            format!("{} active jobs", self.active)
        } else {
            self.cpu()
        };
        if self.drawer_open && self.selected.is_some() && self.selected_index().is_none() {
            info.push_str("   ·   Selection outside this view");
        } else if available >= 366. {
            info.push_str(&format!(
                "     ·     {} {}     ·     {} reclaimed in 24h",
                self.guests,
                if self.guests == 1 { "guest" } else { "guests" },
                self.reclaimed.len()
            ));
        }
        let bounds = area(x + 12., y, available - 10., 32.);
        if fit(ui, bounds, &info, regular(12.), p.secondary, false) {
            ui.interact(bounds, Id::new("summary"), Sense::hover())
                .on_hover_text(info);
        }
        action
    }
    fn partitions(&mut self, ui: &mut Ui) {
        ui.set_min_width(136.);
        if ui
            .selectable_value(&mut self.filter.partition, None, "All partitions")
            .clicked()
        {
            ui.close()
        }
        ScrollArea::vertical().max_height(240.).show(ui, |ui| {
            for part in &self.partitions {
                if ui
                    .selectable_value(&mut self.filter.partition, Some(part.clone()), part)
                    .clicked()
                {
                    ui.close()
                }
            }
        });
    }
}

trait Toggle<T> {
    fn toggle(&mut self, item: T);
}
impl<T: Ord> Toggle<T> for BTreeSet<T> {
    fn toggle(&mut self, item: T) {
        if !self.remove(&item) {
            self.insert(item);
        }
    }
}

fn view_popup(ui: &Ui, p: Palette, s: &mut Settings, response: &Response) {
    Popup::from_toggle_button_response(response)
        .frame(
            Frame::popup(ui.style())
                .inner_margin(Margin::same(14))
                .corner_radius(9),
        )
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_width(316.);
            let height = (ui.ctx().content_rect().height() - 123.).clamp(280., 480.);
            ScrollArea::vertical()
                .min_scrolled_height(height)
                .max_height(height)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.set_width(316.);
                    ui.spacing_mut().item_spacing = vec2(8., 4.);
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("Table layout").font(semibold(14.)));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .link("Reset")
                                .on_hover_text("Restore Spacious defaults")
                                .clicked()
                            {
                                s.preset(Density::Spacious);
                            }
                        });
                    });
                    let (rail, _) = ui.allocate_exact_size(vec2(316., 38.), Sense::hover());
                    ui.painter().rect_filled(rail, 6., p.canvas);
                    for (i, d) in [Density::Spacious, Density::Standard, Density::Compact]
                        .into_iter()
                        .enumerate()
                    {
                        let (name, icon) = density_label(d);
                        let slot = area(
                            rail.left() + 2. + 104. * i as f32,
                            rail.top() + 3.,
                            104.,
                            32.,
                        );
                        let hit = control(
                            ui,
                            p,
                            slot,
                            Some(icon),
                            name,
                            if s.density == d {
                                Kind::Soft
                            } else {
                                Kind::Quiet
                            },
                        );
                        if hit
                            .on_hover_text(match d {
                                Density::Spacious => "48 px rows with GPU sharing details",
                                Density::Standard => {
                                    "36 px rows with partition, priority and quick filters"
                                }
                                Density::Compact => {
                                    "28 px rows with all columns, GPU strip and actions"
                                }
                            })
                            .clicked()
                        {
                            s.preset(d);
                        }
                    }
                    ui.add_space(6.);
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("Columns").font(semibold(13.)));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.link("Show all").clicked() {
                                s.hidden.clear()
                            }
                        });
                    });
                    super::settings::columns(ui, p, s, 2);
                    ui.add_space(4.);
                    ui.separator();
                    ui.add_space(4.);
                    for (label, state) in [
                        ("CPU usage in toolbar", &mut s.telemetry),
                        ("GPU owners and guests", &mut s.gpu_strip),
                        ("Individual state filters", &mut s.quick_filters),
                        ("Always show row actions", &mut s.row_actions),
                        ("Reduce motion", &mut s.reduced_motion),
                    ] {
                        let (r, hit) = ui.allocate_exact_size(vec2(316., 27.), Sense::click());
                        hit.widget_info(|| {
                            WidgetInfo::selected(WidgetType::Checkbox, true, *state, label)
                        });
                        if hit.hovered() || hit.has_focus() {
                            ui.painter().rect_filled(r, 4., p.hover);
                        }
                        if hit
                            .clone()
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .clicked()
                        {
                            *state = !*state;
                        }
                        ui.painter().text(
                            r.left_center() + vec2(4., 0.),
                            Align2::LEFT_CENTER,
                            label,
                            regular(12.5),
                            p.text,
                        );
                        super::settings::switch(
                            ui,
                            p,
                            r.right_center() - vec2(20., 0.),
                            *state,
                            &hit,
                        );
                    }
                });
        });
}
