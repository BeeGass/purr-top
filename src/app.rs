use egui::{
    Align2, Area, CentralPanel, Context, Frame, Id, Key, Modifiers, Order, Popup, RichText, vec2,
};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
#[cfg(all(test, target_os = "linux"))]
mod gallery;
#[cfg(test)]
mod tests;
use purr_top::{
    model::JobDetail,
    templates::{Settings, Templates},
};

use crate::{
    Mode,
    backend::{Backend, Command, Outcome, Update},
    ui::{
        self, Action,
        drawer::{Drawer, DrawerData},
        queue::{Queue, SEARCH},
        settings::Section,
        submit::{SubmitAction, SubmitForm},
        theme::{self, Palette},
    },
};

struct Toast {
    text: String,
    expires: Instant,
    undo: bool,
    error: bool,
}

pub(crate) struct App {
    backend: Backend,
    queue: Queue,
    settings: Settings,
    templates: Templates,
    saving: Option<Templates>,
    drawer: Drawer,
    detail: Option<std::sync::Arc<JobDetail>>,
    detail_error: Option<String>,
    modal: Option<SubmitForm>,
    pub(crate) inspect_on_arrival: Option<String>,
    page: Option<Section>,
    applied: (bool, purr_top::templates::Accent),
    toasts: VecDeque<Toast>,
}

impl App {
    pub(crate) fn new(
        ctx: &Context,
        mode: Mode,
        backend: Backend,
        settings: Settings,
        templates: Templates,
        warnings: Vec<String>,
    ) -> Self {
        theme::fonts(ctx);
        let palette = Palette::current(ctx, &settings);
        palette.apply(ctx);
        backend.cadence(&settings);
        let mut app = Self {
            applied: (palette.light, settings.accent),
            backend,
            queue: Queue::new(mode),
            settings,
            templates,
            saving: None,
            drawer: Drawer::default(),
            detail: None,
            detail_error: None,
            modal: None,
            inspect_on_arrival: None,
            page: None,
            toasts: VecDeque::new(),
        };
        for w in warnings {
            app.error(w)
        }
        app
    }

    fn toast(&mut self, text: String, undo: bool, error: bool) {
        if undo {
            self.toasts.retain(|t| !t.undo)
        }
        if self.toasts.len() == 2 {
            self.toasts.remove(usize::from(self.toasts[0].undo));
        }
        self.toasts.push_back(Toast {
            text,
            expires: Instant::now() + Duration::from_secs(if undo || error { 8 } else { 4 }),
            undo,
            error,
        });
    }
    fn error(&mut self, text: String) {
        self.toast(text, false, true)
    }
    fn info(&mut self, text: String) {
        self.toast(text, false, false)
    }

    fn poll(&mut self) {
        self.toasts.retain(|t| t.expires > Instant::now());
        if let Some(receipt) = self.backend.inspect.receive() {
            match receipt {
                Ok(detail) => {
                    self.detail = Some(detail);
                    self.detail_error = None;
                }
                Err(error) => self.detail_error = Some(error),
            }
        }
        if self.backend.feed.has_changed().unwrap_or(false) {
            let feed = self.backend.feed.borrow_and_update().clone();
            if !std::sync::Arc::ptr_eq(&feed.snapshot, &self.queue.data) {
                self.queue.replace(feed.snapshot);
            }
            self.queue.offline = feed.offline;
        }
        while let Ok(update) = self.backend.rx.try_recv() {
            match update {
                #[cfg(target_os = "linux")]
                Update::Inspect(id) => self.inspect_on_arrival = Some(id),
                Update::Reclaimed(id, at) => self.queue.note_reclaim(id, at),
                Update::Action(result) => {
                    self.queue.busy = false;
                    match result {
                        Ok(Outcome::Cancelled(id)) => {
                            self.toast(format!("Cancelled #{id}"), true, false)
                        }
                        Ok(Outcome::Submitted { id, name }) => {
                            self.modal = None;
                            self.info(format!("Submitted {name}  #{id}"));
                            self.queue.drawer_open = false;
                            self.clear_detail();
                            self.queue.select(id);
                            self.queue.reveal = true;
                        }
                        Ok(Outcome::Reran(id)) => self.info(format!("Rerun submitted  #{id}")),
                        Ok(Outcome::Restored(restored)) => {
                            self.toasts.retain(|t| !t.undo);
                            match restored {
                                Some(id) => self.info(format!("Restored #{id}")),
                                None => self.info("No cancellation to undo".into()),
                            }
                        }
                        Ok(Outcome::Draft(spec)) => self.modal = Some(SubmitForm::new(*spec)),
                        Err(e) => self.error(format!("{e:#}")),
                    }
                }
                Update::SettingsError(error) => self.error(error),
                Update::Saved(result) => {
                    let pending = self.saving.take();
                    match result {
                        Ok(()) => {
                            if let Some(t) = pending {
                                self.templates = t;
                            }
                            self.info("Template saved".into());
                        }
                        Err(e) => self.error(format!("{e:#}")),
                    }
                }
            }
        }
        if self.queue.data.synced.is_some()
            && let Some(id) = self.inspect_on_arrival.take()
        {
            if self.modal.is_some() {
                self.info("Finish your draft before inspecting a job".into());
            } else if self.queue.data.jobs.iter().any(|job| job.id == id) {
                self.page = None;
                self.inspect(id);
            } else {
                self.info("This job is no longer in the queue or recent history".into());
            }
        }
    }

    fn command(&mut self, cmd: Command) {
        if self.queue.busy {
            self.info("A job action is already in progress".into());
            return;
        }
        match self.backend.commands.try_send(cmd) {
            Ok(()) => self.queue.busy = true,
            Err(_) => self.error("The scheduler worker is unavailable. Reopen purr-top.".into()),
        }
    }

    fn clear_detail(&mut self) {
        self.detail = None;
        self.detail_error = None;
    }

    fn navigate(&mut self, down: bool) {
        if self.queue.navigate(down) && self.queue.drawer_open {
            self.clear_detail();
        }
    }

    fn inspect(&mut self, id: String) {
        if self.queue.drawer_open && self.queue.selected.as_ref() == Some(&id) {
            // A deliberate retry gets a fresh ticket at the end of the frame.
            self.backend.inspect.select(None, self.drawer.section());
        } else {
            self.clear_detail();
        }
        self.queue.drawer_open = true;
        self.queue.select(id);
        self.queue.reveal = self.queue.selected_index().is_some();
        self.queue.dismiss_cancellation();
    }

    fn act(&mut self, ctx: &Context, action: Action) {
        match action {
            Action::Inspect(id) => self.inspect(id),
            Action::Close => {
                self.queue.drawer_open = false;
                self.queue.dismiss_cancellation();
            }
            Action::New if self.queue.mode == Mode::Http => {
                self.info("HTTP is read-only. Use --backend cli to submit jobs.".into())
            }
            Action::New if self.queue.busy => {
                self.info("A job action is already in progress".into())
            }
            Action::New => {
                self.queue.dismiss_cancellation();
                self.page = None;
                let draft = self.settings.new_job(&self.templates);
                self.modal = Some(SubmitForm::new(draft));
            }
            Action::Clone(id) => self.command(Command::Clone(id)),
            Action::Rerun(id) => self.command(Command::Rerun(id)),
            Action::AskCancel(id) => {
                if !self.queue.ask_cancel(id) {
                    self.info("This job is no longer active in the queue".into());
                }
            }
            Action::Cancel(id) => {
                if self.queue.confirm_cancel(&id) {
                    self.command(Command::Cancel(id));
                }
            }
            Action::Keep => {
                self.queue.dismiss_cancellation();
            }
            Action::Undo => {
                if !self.queue.busy
                    && self
                        .toasts
                        .iter()
                        .any(|t| t.undo && t.expires > Instant::now())
                {
                    self.command(Command::Undo);
                }
            }
            Action::Help => self.page = Some(Section::Keyboard),
            Action::Settings => {
                if self.page.take().is_none() {
                    self.page = Some(Section::Appearance);
                    self.queue.dismiss_cancellation();
                }
            }
            Action::Refresh => self.backend.refresh.notify_one(),
        }
        ctx.request_repaint();
    }

    fn keyboard(&mut self, ctx: &Context) {
        self.queue.instant = false;
        if Popup::is_any_open(ctx) {
            return;
        }
        if self.modal.is_none() && ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Comma))
        {
            self.act(ctx, Action::Settings);
            return;
        }
        let key = |key| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        if key(Key::Escape) {
            self.queue.instant = true;
            if self.page.is_some() {
                self.page = None
            } else if self.modal.is_some() {
                if !self.queue.busy {
                    self.modal = None
                }
            } else if !self.queue.dismiss_cancellation() {
                if ctx.memory(|m| {
                    m.has_focus(Id::unique(SEARCH)) || m.had_focus_last_frame(Id::unique(SEARCH))
                }) {
                    ctx.memory_mut(|m| m.surrender_focus(Id::unique(SEARCH)));
                } else {
                    self.act(ctx, Action::Close)
                }
            }
            return;
        }
        if self.modal.is_some() || self.page.is_some() || ctx.egui_wants_keyboard_input() {
            return;
        }
        if key(Key::Slash) {
            ctx.input_mut(|i| {
                i.events
                    .retain(|e| !matches!(e,egui::Event::Text(t) if t=="/"))
            });
            self.queue.focus = true;
        } else if key(Key::N) {
            ctx.input_mut(|i| {
                i.events
                    .retain(|e| !matches!(e,egui::Event::Text(t) if t.eq_ignore_ascii_case("n")))
            });
            self.act(ctx, Action::New)
        } else if key(Key::G) {
            self.queue.instant = true;
            self.settings.gpu_strip = !self.settings.gpu_strip;
        } else if key(Key::R) {
            self.act(ctx, Action::Refresh)
        } else if key(Key::U) {
            self.act(ctx, Action::Undo)
        } else if key(Key::Period) {
            if self.queue.selected_index().is_none() {
                self.navigate(true);
            }
            if let Some(id) = &self.queue.selected
                && self.queue.selected_index().is_some()
            {
                self.queue.reveal = true;
                let menu = Id::unique(("row-menu", id));
                ctx.data_mut(|d| d.insert_temp(menu.with("focused-action"), 0usize));
                Popup::open_id(ctx, menu);
            }
        } else if key(Key::Enter) {
            if let Some(i) = self
                .queue
                .selected_index()
                .or_else(|| (!self.queue.visible.is_empty()).then_some(0))
            {
                self.queue.instant = true;
                self.inspect(self.queue.data.jobs[self.queue.visible[i]].id.clone());
            }
        } else {
            let down = key(Key::J) || key(Key::ArrowDown);
            if down || key(Key::K) || key(Key::ArrowUp) {
                self.navigate(down);
            }
        }
    }

    fn form(&mut self, ctx: &Context, p: Palette) {
        let Some(form) = self.modal.as_mut() else {
            return;
        };
        match form.show(
            ctx,
            p,
            &self.templates,
            self.queue.mode == Mode::Cli,
            self.queue.busy,
        ) {
            Some(SubmitAction::Close) => self.modal = None,
            Some(SubmitAction::Save(spec)) => {
                if self.saving.is_some() {
                    return;
                }
                let mut next = self.templates.clone();
                next.insert(spec.name.clone(), spec);
                if self.backend.save.try_send(next.clone()).is_ok() {
                    self.saving = Some(next)
                } else {
                    self.error("Could not queue template save".into())
                }
            }
            Some(SubmitAction::Submit(spec)) => self.command(Command::Submit(spec)),
            None => {}
        }
    }

    fn notifications(&mut self, ctx: &Context, p: Palette) {
        if self.toasts.is_empty() {
            return;
        }
        let mut undo = false;
        Area::new(Id::unique("toasts"))
            .anchor(Align2::RIGHT_BOTTOM, vec2(-20., -52.))
            .order(Order::Tooltip)
            .fade_in(false)
            .movable(false)
            .show(ctx, |ui| {
                for toast in &self.toasts {
                    Frame::NONE
                        .fill(p.panel)
                        .inner_margin(12)
                        .stroke((1., p.border_strong))
                        .corner_radius(8)
                        .show(ui, |ui| {
                            ui.set_max_width(360.);
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new(&toast.text)
                                        .font(theme::medium(12.5))
                                        .color(if toast.error { p.danger } else { p.text }),
                                );
                                if toast.undo
                                    && ui
                                        .add_enabled_ui(!self.queue.busy, |ui| {
                                            ui::undo_button(ui, p)
                                        })
                                        .inner
                                        .on_disabled_hover_text("Waiting for the scheduler")
                                        .clicked()
                                {
                                    undo = true
                                }
                            });
                        });
                    ctx.request_repaint_after(
                        toast.expires.saturating_duration_since(Instant::now()),
                    );
                }
            });
        if undo {
            self.act(ctx, Action::Undo)
        }
    }

    fn render(&mut self, root: &mut egui::Ui) {
        let ctx = &root.ctx().clone();
        self.poll();
        let before = self.settings.clone();
        self.keyboard(ctx);
        let p = Palette::current(ctx, &self.settings);
        if self.applied != (p.light, self.settings.accent) {
            p.apply(ctx);
            root.set_style(ctx.global_style());
            self.applied = (p.light, self.settings.accent);
        }
        let panel = CentralPanel::default().frame(Frame::NONE.fill(p.canvas));
        if let Some(section) = self.page.as_mut() {
            let action = panel
                .show(root, |ui| {
                    ui::settings::show(
                        ui,
                        p,
                        section,
                        &mut self.settings,
                        &self.queue,
                        &self.templates,
                    )
                })
                .inner;
            if let Some(a) = action {
                self.act(ctx, a)
            }
        } else {
            self.jobs(root, p, panel);
        }
        // A frozen log tail and an obscured inspector need no scheduler I/O.
        let active = self.queue.drawer_open
            && self.page.is_none()
            && self.modal.is_none()
            && !(self.drawer.paused() && self.detail.is_some());
        self.backend.inspect.select(
            self.queue.selected.as_deref().filter(|_| active),
            self.drawer.section(),
        );
        if before != self.settings {
            self.backend.preferences(&self.settings);
            ctx.request_repaint();
        }
        self.notifications(ctx, p);
    }

    fn jobs(&mut self, root: &mut egui::Ui, p: Palette, panel: CentralPanel) {
        let ctx = &root.ctx().clone();
        let main = panel
            .show(root, |ui| self.queue.show(ui, p, &mut self.settings))
            .inner;
        if let Some(action) = main {
            self.act(ctx, action)
        }
        let job = self.queue.selected_job();
        let previous_section = self.drawer.section();
        if let Some(action) = self.drawer.show(
            ctx,
            p,
            DrawerData {
                top: crate::ui::queue::COMMAND_HEIGHT,
                utc: self.settings.utc,
                follow_logs: self.settings.follow_logs,
                gpus: &self.queue.data.gpus,
                open: self.queue.drawer_open,
                job,
                detail: self.detail.as_deref(),
                error: self.detail_error.as_deref(),
                read_only: self.queue.mode == Mode::Http,
                busy: self.queue.busy,
                confirming: job.is_some_and(|job| self.queue.is_confirming(job)),
                instant: self.queue.instant || self.settings.reduced_motion,
            },
        ) {
            self.act(ctx, action)
        }
        if self.drawer.section() != previous_section {
            self.clear_detail();
        }
        self.form(ctx, p);
    }
}

impl eframe::App for App {
    fn ui(&mut self, root: &mut egui::Ui, _frame: &mut eframe::Frame) {
        root.ctx().input(|input| {
            let viewport = input.viewport();
            if let Some(max) = viewport.maximized {
                self.settings.maximized = max;
            }
            if !self.settings.maximized
                && !viewport.minimized.unwrap_or(false)
                && !viewport.fullscreen.unwrap_or(false)
            {
                if let Some(inner) = viewport.inner_rect {
                    self.settings.size = inner.size().into();
                }
                if let Some(outer) = viewport.outer_rect {
                    self.settings.position = Some(outer.min.into());
                }
            }
        });
        self.render(root);
    }

    fn on_exit(&mut self) {
        self.backend.persist(&self.settings);
    }
}
