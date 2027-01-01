use chrono::{DateTime, Local};
use egui::{
    Align, Align2, Area, Color32, Context, CursorIcon, Frame, Id, Label, Layout, Margin, Order,
    Rect, RichText, Role, ScrollArea, Sense, Ui, WidgetInfo, vec2,
};
use purr_top::{
    client::DetailScope as Tab,
    model::{GpuRole, GpuSlot, JobDetail, JobEvent, JobRecord, Status},
};

use super::submit::close_button;
use super::theme::{Palette, medium, mono, regular, semibold};
use super::{Action, Icon, Kind, control, fit, pill, track};

// GUARDRAIL-ALLOW(DESIGN-BOOL-STATE-MATRIX): owner=desktop reason=These are independent display and capability inputs to a frame.
pub(crate) struct DrawerData<'a> {
    pub(crate) top: f32,
    pub(crate) gpus: &'a [GpuSlot],
    pub(crate) instant: bool,
    pub(crate) utc: bool,
    pub(crate) follow_logs: bool,
    pub(crate) open: bool,
    pub(crate) job: Option<&'a JobRecord>,
    pub(crate) detail: Option<&'a JobDetail>,
    pub(crate) error: Option<&'a str>,
    pub(crate) read_only: bool,
    pub(crate) busy: bool,
    pub(crate) confirming: bool,
}

#[derive(Default)]
enum LogView {
    #[default]
    Following,
    AwaitingOutput,
    Paused(Vec<String>),
}

impl LogView {
    fn new(follow: bool) -> Self {
        if follow {
            Self::Following
        } else {
            Self::AwaitingOutput
        }
    }

    fn observe(&mut self, lines: &[String]) {
        if matches!(self, Self::AwaitingOutput) && lines.iter().any(|line| !line.trim().is_empty())
        {
            *self = Self::Paused(lines.to_vec());
        }
    }

    fn lines<'a>(&'a self, live: &'a [String]) -> &'a [String] {
        match self {
            Self::Paused(frozen) => frozen,
            Self::Following | Self::AwaitingOutput => live,
        }
    }
}

#[derive(Default)]
pub(crate) struct Drawer {
    job_id: String,
    tab: Tab,
    log_view: LogView,
    reset_log_scroll: bool,
    copied: Option<(Id, f64)>,
}

impl Drawer {
    pub(crate) fn section(&self) -> Tab {
        self.tab
    }

    pub(crate) fn paused(&self) -> bool {
        self.tab == Tab::Logs && matches!(self.log_view, LogView::Paused(_))
    }

    fn select_job(&mut self, id: &str, follow_logs: bool) {
        if self.job_id != id {
            *self = Self {
                job_id: id.to_owned(),
                tab: self.tab,
                log_view: LogView::new(follow_logs),
                reset_log_scroll: true,
                ..Self::default()
            };
        }
    }

    pub(crate) fn show(
        &mut self,
        ctx: &Context,
        p: Palette,
        data: DrawerData<'_>,
    ) -> Option<Action> {
        let slide = ctx.animate_bool_with_time_and_easing(
            Id::unique("drawer-slide"),
            data.open,
            if data.instant { 0.0 } else { 0.18 },
            egui::emath::easing::cubic_out,
        );
        if slide <= 0. {
            if !data.open && !self.job_id.is_empty() {
                *self = Self::default();
            }
            return None;
        }
        let mut screen = ctx.content_rect();
        screen.min.y += data.top;
        if screen.height() <= 0. {
            return None;
        }
        let size = vec2(420_f32.min(screen.width()), screen.height());
        let origin = screen.right_top() - vec2(size.x * slide, 0.);
        Area::new(Id::unique("job-drawer"))
            .order(Order::Foreground)
            .fixed_pos(origin)
            .default_size(size)
            .constrain(false)
            .fade_in(false)
            .interactable(data.open)
            .show(ctx, |ui| {
                ui.set_min_size(size);
                ui.set_max_size(size);
                let bounds = Rect::from_min_size(ui.max_rect().min, size);
                ui.set_clip_rect(bounds.intersect(screen));
                ui.painter().rect_filled(bounds, 0., p.panel);
                ui.painter()
                    .vline(bounds.left() + 0.5, bounds.y_range(), (1., p.border_strong));
                ui.spacing_mut().item_spacing.y = 0.;
                let job = data.job.or_else(|| data.detail.map(|d| &d.record));
                let Some(job) = job else {
                    return Frame::NONE
                        .inner_margin(24)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("Job unavailable")
                                        .font(semibold(17.))
                                        .color(p.text),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    close_button(ui, p).clicked().then_some(Action::Close)
                                })
                                .inner
                            })
                            .inner
                        })
                        .inner;
                };
                self.select_job(&job.id, data.follow_logs);
                let before = self.tab;
                let mut action = self.header(ui, p, job, &data);
                let detail = data
                    .detail
                    .filter(|d| d.record.id == job.id && before == self.tab);
                if let Some(error) = data.error.filter(|_| before == self.tab) {
                    Frame::NONE
                        .inner_margin(Margin::symmetric(24, 12))
                        .show(ui, |ui| {
                            ui.add(Label::new(RichText::new(error).color(p.danger)).truncate())
                                .on_hover_text(error);
                        });
                }
                if let Some(detail) = detail {
                    if self.tab == Tab::Logs {
                        self.logs(ui, p, detail, data.read_only);
                    } else {
                        ScrollArea::vertical()
                            .id_salt(("job-content", &job.id, std::mem::discriminant(&self.tab)))
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                let gutter = if size.y < 600. { 16 } else { 24 };
                                Frame::NONE
                                    .inner_margin(Margin::symmetric(24, gutter))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.spacing_mut().interact_size.y = 20.;
                                        ui.spacing_mut().item_spacing = vec2(8., 4.);
                                        if self.tab == Tab::Overview {
                                            if let Some(next) =
                                                self.overview(ui, p, job, detail, &data)
                                            {
                                                action = Some(next);
                                            }
                                        } else {
                                            timeline(ui, p, detail, data.read_only, data.utc);
                                        }
                                    });
                            });
                    }
                } else if data.error.is_none() {
                    Frame::NONE.inner_margin(24).show(ui, |ui| {
                        ui.label(RichText::new("Loading job details…").color(p.secondary));
                    });
                }
                action.filter(|_| data.open)
            })
            .inner
    }

    fn header(
        &mut self,
        ui: &mut Ui,
        p: Palette,
        job: &JobRecord,
        data: &DrawerData<'_>,
    ) -> Option<Action> {
        let mut action = None;
        let compact = ui.available_height() < 600.;
        Frame::NONE
            .inner_margin(Margin {
                left: 24,
                right: 24,
                top: if compact { 12 } else { 20 },
                bottom: 0,
            })
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(8., 4.);
                let (title, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 28.), Sense::hover());
                let mut label = title;
                label.max.x -= 36.;
                if fit(ui, label, &job.name, semibold(20.), p.text, false) {
                    ui.interact(label, ui.scope_id().with("job-name"), Sense::hover())
                        .on_hover_text(&job.name);
                }
                let close =
                    Rect::from_center_size(title.right_center() - vec2(14., 0.), vec2(28., 28.));
                if control(ui, p, close, Some(Icon::Close), "", Kind::Quiet)
                    .on_hover_text("Close (Esc)")
                    .clicked()
                {
                    action = Some(Action::Close);
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().interact_size.y = 22.;
                    ui.label(
                        RichText::new(format!("#{}", job.id))
                            .font(mono(12.5))
                            .color(p.secondary),
                    );
                    let measured =
                        ui.painter()
                            .layout_no_wrap(job.user.clone(), regular(13.), p.secondary);
                    let width = measured.size().x.min((ui.available_width() - 126.).max(1.));
                    let (rect, hit) = ui.allocate_exact_size(vec2(width, 22.), Sense::hover());
                    if fit(ui, rect, &job.user, regular(13.), p.secondary, false) {
                        hit.on_hover_text(&job.user);
                    }
                    pill(ui, p, job.status());
                });
                ui.add_space(if compact { 2. } else { 8. });
                if data.read_only {
                    ui.label(RichText::new("Read-only connection").color(p.secondary))
                        .on_hover_text("Use --backend cli to manage jobs.");
                } else {
                    ui.add_enabled_ui(!data.busy, |ui| {
                        let (row, _) =
                            ui.allocate_exact_size(vec2(ui.available_width(), 30.), Sense::hover());
                        let slot = |x: f32, w: f32| {
                            Rect::from_min_size(row.min + vec2(x, 0.), vec2(w, 30.))
                        };
                        let right = row.width();
                        if data.confirming && job.state.is_active() {
                            ui.painter().text(
                                row.left_center(),
                                Align2::LEFT_CENTER,
                                "Cancel this job?",
                                medium(13.),
                                p.text,
                            );
                            if control(ui, p, slot(right - 190., 66.), None, "Keep", Kind::Soft)
                                .clicked()
                            {
                                action = Some(Action::Keep);
                            }
                            if control(
                                ui,
                                p,
                                slot(right - 116., 116.),
                                Some(Icon::Stop),
                                "Cancel job",
                                Kind::Destructive,
                            )
                            .clicked()
                            {
                                action = Some(Action::Cancel(job.id.clone()));
                            }
                        } else {
                            if control(
                                ui,
                                p,
                                slot(-8., 76.),
                                Some(Icon::Clone),
                                "Clone",
                                Kind::Quiet,
                            )
                            .on_hover_text("Edit a copy before submitting")
                            .clicked()
                            {
                                action = Some(Action::Clone(job.id.clone()));
                            }
                            if control(
                                ui,
                                p,
                                slot(80., 78.),
                                Some(Icon::Rerun),
                                "Rerun",
                                Kind::Quiet,
                            )
                            .on_hover_text("Submit this job again immediately")
                            .clicked()
                            {
                                action = Some(Action::Rerun(job.id.clone()));
                            }
                            if job.state.is_active()
                                && control(
                                    ui,
                                    p,
                                    slot(right - 80., 88.),
                                    Some(Icon::Stop),
                                    "Cancel",
                                    Kind::Quiet,
                                )
                                .on_hover_text("Cancel this job after confirmation")
                                .clicked()
                            {
                                action = Some(Action::AskCancel(job.id.clone()));
                            }
                        }
                    })
                    .response
                    .on_disabled_hover_text("Waiting for the scheduler");
                }
                ui.add_space(if compact { 2. } else { 8. });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.;
                    let width = ui.available_width() / 3.;
                    for (tab, text) in [
                        (Tab::Overview, "Overview"),
                        (Tab::Timeline, "Timeline"),
                        (Tab::Logs, "Logs"),
                    ] {
                        let (rect, response) =
                            ui.allocate_exact_size(vec2(width, 40.), Sense::click());
                        if response.clicked() {
                            self.tab = tab;
                        }
                        let active = self.tab == tab;
                        response
                            .widget_info(|| WidgetInfo::selected(Role::Button, true, active, text));
                        if response.hovered() || response.has_focus() {
                            ui.painter()
                                .rect_filled(rect.shrink2(vec2(0., 4.)), 6., p.hover);
                        }
                        let font = if active { semibold(13.) } else { medium(13.) };
                        let ink = if active { p.text } else { p.secondary };
                        let label = ui.painter().text(
                            rect.center(),
                            Align2::CENTER_CENTER,
                            text,
                            font,
                            ink,
                        );
                        if active {
                            let bar = Rect::from_center_size(
                                rect.center_bottom() - vec2(0., 1.),
                                vec2(label.width() + 16., 2.),
                            );
                            ui.painter().rect_filled(bar, 1., p.accent);
                        }
                        response.on_hover_cursor(CursorIcon::PointingHand);
                    }
                });
            });
        ui.painter().hline(
            ui.max_rect().x_range(),
            ui.cursor().top() + 0.5,
            (1., p.border_subtle),
        );
        action
    }

    fn copy(&mut self, ui: &Ui, id: Id, value: String) {
        ui.ctx().copy_text(value);
        self.copied = Some((id, ui.input(|i| i.time) + 1.5));
        ui.ctx().request_repaint();
        ui.ctx().request_repaint_after_secs(1.5);
    }

    fn copied(&self, ui: &Ui, id: Id) -> bool {
        self.copied
            .is_some_and(|(last, until)| last == id && ui.input(|i| i.time) < until)
    }

    fn overview(
        &mut self,
        ui: &mut Ui,
        p: Palette,
        job: &JobRecord,
        detail: &JobDetail,
        data: &DrawerData<'_>,
    ) -> Option<Action> {
        let mut action = None;
        let spec = &detail.spec;
        let title = match job.status() {
            Status::Pending => "Why this job is waiting",
            Status::Guest => "Borrowed capacity",
            Status::Running if job.gpu_role == Some(GpuRole::OwnerLending) => "GPU lending",
            Status::Running => "Why this job is running",
            Status::Reclaimed => "Why the GPU was reclaimed",
            Status::Preempted => "Why this job was preempted",
            Status::Failed => "Why this job failed",
            Status::Completed => "Result",
            Status::Cancelled => "Cancellation",
        };
        heading(ui, p, title);
        let summary = detail
            .why_summary
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or("No scheduling explanation is available.");
        prose(ui, p.text, summary);
        if let Some(reason) = job
            .reclaim_reason
            .as_deref()
            .filter(|s| !s.is_empty() && !summary.contains(*s))
        {
            prose(ui, p.secondary, reason);
        }
        if !detail.why_suggestions.is_empty() {
            ui.add_space(6.);
            let copied = detail
                .why_suggestions
                .iter()
                .enumerate()
                .any(|(i, _)| self.copied(ui, ui.scope_id().with(("suggestion", i))));
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Suggestions")
                        .font(medium(12.5))
                        .color(p.secondary),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let label = if copied { "Copied" } else { "Click to copy" };
                    ui.label(RichText::new(label).font(regular(11.5)).color(p.muted));
                });
            });
            for (i, text) in detail.why_suggestions.iter().enumerate() {
                let id = ui.scope_id().with(("suggestion", i));
                let copied = self.copied(ui, id);
                let col = if copied {
                    p.ink(Status::Running)
                } else {
                    p.text
                };
                let label = RichText::new(text)
                    .font(regular(13.))
                    .line_height(Some(19.))
                    .color(col);
                let hit = ui
                    .horizontal_top(|ui| {
                        let (bullet, _) = ui.allocate_exact_size(vec2(12., 19.), Sense::hover());
                        if copied {
                            Icon::Check.paint(
                                ui.painter(),
                                Rect::from_center_size(bullet.center(), vec2(14., 14.)),
                                col,
                            );
                        } else {
                            ui.painter().circle_filled(bullet.center(), 2., p.accent);
                        }
                        ui.add(
                            Label::new(label)
                                .wrap()
                                .selectable(false)
                                .sense(Sense::click()),
                        )
                    })
                    .inner
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(if copied { "Copied" } else { "Copy suggestion" });
                if hit.clicked() {
                    self.copy(ui, id, text.clone());
                }
            }
        }

        section(ui, p, "Allocation");
        let mut cards = data
            .gpus
            .iter()
            .filter(|g| {
                g.owner_job.as_ref() == Some(&job.id) || g.guest_job.as_ref() == Some(&job.id)
            })
            .peekable();
        let sampled = cards.peek().is_some();
        for slot in cards {
            if let Some(next) = gpu_assignment(ui, p, slot, &job.id) {
                action = Some(next);
            }
        }
        let devices = gpu_request(spec.gpus, spec.gpu_type.as_deref());
        pair(ui, p, "Partition", &spec.partition);
        let requested = format!(
            "{} · {} · {} GB{devices}",
            units(spec.nodes, "node"),
            units(spec.cpus, "CPU"),
            spec.memory_gb
        );
        pair(ui, p, "Requested", &requested);
        if !job.nodes.is_empty() {
            pair(ui, p, "Node list", &job.nodes.join(", "));
        }
        if !sampled && (spec.gpus > 0 || job.gpu_role.is_some()) {
            let role = match job.gpu_role {
                Some(GpuRole::OwnerLending) => "Owner lending spare capacity",
                Some(GpuRole::SpareGuest) => "Guest using spare capacity",
                Some(GpuRole::Dedicated) => "Dedicated",
                None if spec.spare => "Guest requested",
                None => "Dedicated requested",
            };
            pair(ui, p, "GPU role", role);
        }
        let priority = if spec.priority != 0 && spec.priority != job.priority {
            format!("{} requested · {} assigned", spec.priority, job.priority)
        } else {
            job.priority.to_string()
        };
        pair(ui, p, "Priority", &priority);
        pair(ui, p, "Time limit", &duration(spec.time_limit_secs));
        if let Some(start) = job.started_at {
            pair(ui, p, "Elapsed", &duration(job.elapsed_secs));
            pair(ui, p, "Started", &timestamp(start, data.utc));
        }
        pair(ui, p, "Submitted", &timestamp(job.submitted_at, data.utc));

        divider(ui, p);
        ui.horizontal(|ui| {
            heading(ui, p, "Command");
            if !spec.command.is_empty() {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if self.copy_button(ui, p, "command", "Copy", true) {
                        self.copy(ui, Id::unique("command"), spec.command.clone());
                    }
                });
            }
        });
        if spec.command.is_empty() {
            prose(ui, p.secondary, "No command was recorded.");
        } else {
            ui.add(
                Label::new(
                    RichText::new(&spec.command)
                        .font(mono(12.5))
                        .line_height(Some(19.))
                        .color(p.text),
                )
                .wrap()
                .selectable(true),
            );
        }
        ui.add_space(6.);
        pair(ui, p, "Directory", &spec.working_dir);
        if let Some(checkpoint) = &spec.checkpoint_cmd {
            pair(ui, p, "Checkpoint", checkpoint);
        }
        if !spec.env.is_empty() {
            ui.add_space(8.);
            let text = format!("Environment ({})", spec.env.len());
            egui::CollapsingHeader::new(RichText::new(text).font(medium(13.)).color(p.secondary))
                .id_salt(("environment", &job.id))
                .show(ui, |ui| {
                    for (key, value) in &spec.env {
                        let text = RichText::new(format!("{key}={value}"))
                            .font(mono(12.))
                            .color(p.text);
                        ui.add(Label::new(text).wrap().selectable(true));
                    }
                });
        }
        action
    }

    fn copy_button(&self, ui: &mut Ui, p: Palette, key: &str, label: &str, enabled: bool) -> bool {
        let copied = self.copied(ui, Id::unique(key));
        let (glyph, text) = if copied {
            (Icon::Check, "Copied")
        } else {
            (Icon::Clone, label)
        };
        ui.add_enabled_ui(enabled, |ui| {
            let (slot, _) = ui.allocate_exact_size(vec2(88., 28.), Sense::hover());
            control(ui, p, slot, Some(glyph), text, Kind::Quiet).clicked()
        })
        .inner
    }

    fn logs(&mut self, ui: &mut Ui, p: Palette, detail: &JobDetail, read_only: bool) {
        Frame::NONE
            .inner_margin(Margin::symmetric(24, 12))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let mut follow = matches!(self.log_view, LogView::Following);
                    let toggle = ui.add_enabled(
                        !read_only || !detail.log_tail.is_empty(),
                        egui::Checkbox::new(
                            &mut follow,
                            RichText::new("Auto-scroll").font(medium(12.5)),
                        ),
                    );
                    if toggle
                        .on_hover_text("Follow the latest output for this job")
                        .changed()
                    {
                        self.log_view = LogView::new(follow);
                        self.reset_log_scroll = follow;
                    }
                    self.log_view.observe(&detail.log_tail);
                    if !follow {
                        ui.label(RichText::new("Paused").font(medium(12.)).color(p.secondary));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let lines = self.log_view.lines(&detail.log_tail);
                        if self.copy_button(ui, p, "log-tail", "Copy all", !lines.is_empty()) {
                            self.copy(ui, Id::unique("log-tail"), lines.join("\n"));
                        }
                    });
                });
            });
        let dark = Palette::new(false);
        ui.painter()
            .rect_filled(ui.available_rect_before_wrap(), 0., dark.canvas);
        Frame::NONE.inner_margin(12).show(ui, |ui| {
            let lines = self.log_view.lines(&detail.log_tail);
            if lines.is_empty() {
                let message = if read_only {
                    "Use --backend cli to follow job output."
                } else if detail.record.state.is_active() {
                    "No output yet."
                } else {
                    "No output was recorded for this job."
                };
                ui.label(RichText::new(message).font(mono(12.)).color(dark.muted));
                return;
            }
            ui.spacing_mut().item_spacing = vec2(12., 0.);
            ui.spacing_mut().interact_size.y = 20.;
            ui.visuals_mut().selection.bg_fill = dark.selected;
            let following = matches!(self.log_view, LogView::Following);
            let mut scroll = ScrollArea::both()
                .id_salt(("log-tail", &self.job_id))
                .auto_shrink([false, false])
                .stick_to_bottom(following);
            if std::mem::take(&mut self.reset_log_scroll) {
                let offset = if following {
                    (lines.len() as f32 * 20. - ui.available_height()).max(0.)
                } else {
                    0.
                };
                scroll = scroll.vertical_scroll_offset(offset);
            }
            let output = scroll.show_rows(ui, 20., lines.len(), |ui, range| {
                for i in range {
                    ui.horizontal(|ui| {
                        let number = RichText::new(format!("{:>3}", i + 1))
                            .font(mono(11.))
                            .color(dark.muted);
                        ui.add(Label::new(number).selectable(false));
                        let text = RichText::new(&lines[i]).font(mono(12.)).color(dark.text);
                        ui.add(Label::new(text).extend().selectable(true));
                    });
                }
            });
            // Freeze the visible tail on manual scroll. The backend keeps
            // following the job, so a resume always jumps to current output.
            let bottom = output.state.clamped_offset().y + output.inner_rect.height();
            if following && bottom + 1. < output.content_size.y {
                self.log_view = LogView::Paused(detail.log_tail.clone());
                ui.ctx().request_repaint();
            }
        });
    }
}

fn units(n: u32, unit: &str) -> String {
    let suffix = if n == 1 { "" } else { "s" };
    format!("{n} {unit}{suffix}")
}

fn gpu_request(count: u32, model: Option<&str>) -> String {
    match (count, model) {
        (0, _) => String::new(),
        (n, Some(s)) if s.eq_ignore_ascii_case("shard") => format!(" · {}", units(n, "shard")),
        (n, Some(s)) if !s.is_empty() && s != "GPU" => format!(" · {n} × {s}"),
        (n, _) => format!(" · {}", units(n, "GPU")),
    }
}

fn gpu_assignment(ui: &mut Ui, p: Palette, slot: &GpuSlot, selected: &str) -> Option<Action> {
    let mut action = None;
    let card = format!("{}:{}  ·  {}", slot.node, slot.index, slot.model);
    ui.add(
        Label::new(RichText::new(card).font(mono(12.5)).color(p.text))
            .wrap()
            .selectable(true),
    );
    if slot.measured {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 5.), Sense::hover());
        track(
            ui,
            r,
            p,
            slot.owner_util_pct / 100.,
            slot.guest_util_pct / 100.,
            p.status(Status::Running),
        );
    }
    for (id, label, util, state) in [
        (
            &slot.owner_job,
            "Owner",
            slot.owner_util_pct,
            Status::Running,
        ),
        (&slot.guest_job, "Guest", slot.guest_util_pct, Status::Guest),
    ] {
        if let Some(id) = id {
            ui.horizontal(|ui| {
                let (mark, _) = ui.allocate_exact_size(vec2(8., 18.), Sense::hover());
                ui.painter()
                    .circle_filled(mark.center(), 3., p.status(state));
                ui.label(RichText::new(label).font(regular(12.5)).color(p.secondary));
                let label = RichText::new(format!("#{id}")).font(mono(12.5));
                if selected == id {
                    ui.label(label.color(p.text));
                } else if ui
                    .link(label.color(p.ink(state)).underline())
                    .on_hover_text(format!("Inspect #{id}"))
                    .clicked()
                {
                    action = Some(Action::Inspect(id.clone()));
                }
                if slot.measured {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("{util:.0}%"))
                                .font(mono(12.))
                                .color(p.ink(state)),
                        );
                    });
                }
            });
        }
    }
    ui.add_space(8.);
    action
}

fn pair(ui: &mut Ui, p: Palette, key: &str, value: &str) {
    ui.horizontal_top(|ui| {
        let text = RichText::new(key)
            .font(regular(12.5))
            .line_height(Some(18.))
            .color(p.secondary);
        ui.allocate_ui_with_layout(vec2(96., 18.), Layout::left_to_right(Align::Min), |ui| {
            ui.set_width(96.);
            ui.label(text);
        });
        let value = if value.is_empty() { "—" } else { value };
        let text = RichText::new(value)
            .font(mono(12.5))
            .line_height(Some(18.))
            .color(p.text);
        ui.add(Label::new(text).wrap().selectable(true));
    });
}

fn prose(ui: &mut Ui, ink: Color32, text: &str) {
    let label = RichText::new(text)
        .font(regular(13.))
        .line_height(Some(20.))
        .color(ink);
    ui.add(Label::new(label).wrap().selectable(true));
}

fn heading(ui: &mut Ui, p: Palette, text: &str) {
    ui.label(
        RichText::new(text)
            .font(semibold(14.))
            .line_height(Some(22.))
            .color(p.text),
    );
}

fn divider(ui: &mut Ui, p: Palette) {
    ui.add_space(12.);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.), Sense::hover());
    ui.painter().rect_filled(r, 0., p.border_subtle);
    ui.add_space(12.);
}

fn section(ui: &mut Ui, p: Palette, text: &str) {
    divider(ui, p);
    heading(ui, p, text);
    ui.add_space(2.);
}

fn timestamp(secs: i64, utc: bool) -> String {
    DateTime::from_timestamp(secs, 0)
        .filter(|_| secs > 0)
        .map(|time| {
            if utc {
                time.format("%b %d  %H:%M:%S UTC").to_string()
            } else {
                time.with_timezone(&Local)
                    .format("%b %d  %H:%M:%S UTC%:z")
                    .to_string()
            }
        })
        .unwrap_or_default()
}

fn duration(secs: u64) -> String {
    format!("{:02}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
}

fn timeline(ui: &mut Ui, p: Palette, detail: &JobDetail, read_only: bool, utc: bool) {
    if detail.events.is_empty() {
        let message = if read_only {
            "Use --backend cli to inspect the job timeline."
        } else {
            "No lifecycle events recorded for this job."
        };
        prose(ui, p.secondary, message);
        return;
    }
    let mut previous = None;
    ui.spacing_mut().item_spacing.y = 16.;
    for event in &detail.events {
        ui.horizontal_top(|ui| {
            let (mark, _) = ui.allocate_exact_size(vec2(12., 20.), Sense::hover());
            let center = mark.center();
            if let Some(y) = previous {
                ui.painter()
                    .vline(center.x, y..=center.y - 4., (1., p.border_strong));
            }
            ui.painter()
                .circle_filled(center, 4., event_color(p, event, detail.record.status()));
            previous = Some(center.y + 4.);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.;
                let mut kind = event.kind.replace('_', " ");
                if let Some(first) = kind.get_mut(0..1) {
                    first.make_ascii_uppercase();
                }
                let (r, hit) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 20.), Sense::hover());
                let time = ui.painter().text(
                    r.right_center(),
                    Align2::RIGHT_CENTER,
                    timestamp(event.timestamp, utc),
                    mono(11.5),
                    p.muted,
                );
                let mut title = r;
                title.set_right(time.left() - 12.);
                if fit(ui, title, &kind, semibold(13.), p.text, false) {
                    hit.on_hover_text(&kind);
                }
                prose(ui, p.secondary, &event.message);
            });
        });
    }
}

fn event_color(p: Palette, event: &JobEvent, state: Status) -> Color32 {
    let status = match event.kind.to_lowercase().as_str() {
        "submitted" | "reservation" | "reserved" | "held" | "requeued" => Status::Pending,
        "started" | "placement" | "progress" | "resumed" | "restored" => Status::Running,
        "guest" | "lending" | "utilization" | "gpu_paused" | "gpu_resumed" => Status::Guest,
        "reclaimed" | "gpu_reclaimed" | "preempting" | "preempted" => Status::Reclaimed,
        "failed" => Status::Failed,
        "finished" => state,
        _ => Status::Completed,
    };
    p.status(status)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{CentralPanel, Event, Modifiers, PointerButton, RawInput, Shape};

    #[test]
    fn timestamps_keep_the_event_day_clock_and_zone() {
        let seconds = 1_704_067_200;
        assert_eq!(timestamp(seconds, true), "Jan 01  00:00:00 UTC");
        let local = DateTime::from_timestamp(seconds, 0)
            .unwrap()
            .with_timezone(&Local);
        assert_eq!(
            timestamp(seconds, false),
            format!("{} UTC{}", local.format("%b %d  %H:%M:%S"), local.offset())
        );
        assert!(timestamp(0, false).is_empty());
        assert!(timestamp(i64::MAX, true).is_empty());
    }

    #[test]
    fn a_paused_job_waits_for_output_and_a_manual_resume_lasts_until_selection_changes() {
        let mut drawer = Drawer {
            tab: Tab::Logs,
            ..Drawer::default()
        };
        drawer.select_job("73", false);
        drawer.log_view.observe(&[]);
        drawer.log_view.observe(&[" ".into()]);
        assert!(matches!(drawer.log_view, LogView::AwaitingOutput));

        let first = ["first line".into()];
        let latest = ["latest line".into()];
        drawer.log_view.observe(&first);
        drawer.log_view.observe(&latest);
        assert_eq!(drawer.log_view.lines(&latest), first);

        drawer.log_view = LogView::new(true);
        drawer.select_job("73", false);
        assert_eq!(drawer.log_view.lines(&latest), latest);
        assert!(matches!(drawer.log_view, LogView::Following));
        drawer.select_job("94", false);
        assert!(matches!(drawer.log_view, LogView::AwaitingOutput));
        assert!(drawer.tab == Tab::Logs);
        drawer.select_job("95", true);
        assert!(matches!(drawer.log_view, LogView::Following));
    }

    #[test]
    fn requested_devices_distinguish_cpu_only_cards_and_shards() {
        assert_eq!(gpu_request(0, None), "");
        assert_eq!(gpu_request(1, None), " · 1 GPU");
        assert_eq!(gpu_request(2, Some("H100")), " · 2 × H100");
        assert_eq!(gpu_request(8, Some("shard")), " · 8 shards");
    }

    #[test]
    fn unmeasured_slot_keeps_peer_navigation_without_claiming_zero_use() {
        let slot = GpuSlot {
            node: "lyra-01".into(),
            index: 0,
            model: "H100".into(),
            owner_job: Some("73".into()),
            guest_job: Some("94".into()),
            measured: false,
            owner_util_pct: 0.,
            guest_util_pct: 0.,
            idle_measured: false,
            idle_secs: 0,
            lend_enabled: true,
        };
        let ctx = Context::default();
        super::super::theme::fonts(&ctx);
        let render = |events| {
            let mut action = None;
            let output = crate::ui::test_frame(
                &ctx,
                RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    CentralPanel::default().show(ui, |ui| {
                        action = gpu_assignment(ui, Palette::new(false), &slot, "94");
                    });
                },
            );
            (output, action)
        };
        let (output, _) = render(vec![]);
        let mut peer = None;
        for shape in output.shapes {
            if let Shape::Text(t) = shape.shape {
                assert!(!t.galley.text().contains('%'));
                if t.galley.text() == "#73" {
                    peer = Some(t.pos + t.galley.size() / 2.);
                }
            }
        }
        let pos = peer.expect("the owner must stay visible when no sample is available");
        let click = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        render(vec![Event::PointerMoved(pos), click(true)]);
        let (_, action) = render(vec![click(false)]);
        assert!(matches!(action,Some(Action::Inspect(id)) if id=="73"));
    }
}
