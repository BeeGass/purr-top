use std::{collections::BTreeMap, rc::Rc};

use egui::{
    Align, Align2, Color32, Context, CursorIcon, Frame, Id, Label, Layout, Margin, Modal, Popup,
    PopupCloseBehavior, Rect, Response, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextEdit,
    Ui, WidgetInfo, WidgetType, vec2,
};
use purr_top::{
    client::cli::batch_preview,
    model::{JobSpec, Status, parse_duration, parse_env},
    templates::Templates,
};

use super::theme::{Palette, medium, mono, regular, semibold};
use super::{Kind, button, control, fit, icons::Icon};

pub(crate) enum SubmitAction {
    Close,
    Save(JobSpec),
    Submit(JobSpec),
}

// Numeric fields stay editable even while the user has cleared a value.
// GUARDRAIL-ALLOW(DESIGN-BOOL-STATE-MATRIX): owner=desktop reason=Field interaction, GPU mode and expansion are orthogonal.
pub(crate) struct SubmitForm {
    name: String,
    partition: String,
    nodes: String,
    cpus: String,
    gpus: String,
    memory: String,
    limit: String,
    priority: String,
    gpu_type: String,
    directory: String,
    command: String,
    env: String,
    spare: bool,
    checkpoint: String,
    advanced: bool,
    focus_command: bool,
    name_touched: bool,
    command_touched: bool,
    copied: Option<(String, f64)>,
    replacing: Option<JobSpec>,
    cached_review: Option<CachedReview>,
}

struct CachedReview {
    cli: bool,
    value: Rc<Review>,
}

#[derive(Default)]
struct Review {
    errors: BTreeMap<&'static str, String>,
    spec: Option<JobSpec>,
    preview: String,
    single_line_preview: Option<String>,
    mock_only: bool,
}

impl Review {
    fn copyable(&self) -> bool {
        self.spec.is_some() && !self.mock_only && !self.preview.is_empty()
    }

    fn advanced_error(&self) -> bool {
        self.errors.keys().any(|&field| {
            matches!(
                field,
                "Nodes"
                    | "Priority"
                    | "GPU type"
                    | "Working directory"
                    | "Environment"
                    | "Checkpoint command"
            )
        })
    }
}

impl SubmitForm {
    pub(crate) fn new(spec: JobSpec) -> Self {
        let secs = spec.time_limit_secs;
        let advanced = spec.nodes != 1
            || spec.priority != 0
            || spec.gpu_type.is_some()
            || !spec.working_dir.is_empty()
            || !spec.env.is_empty()
            || spec.spare
            || spec.checkpoint_cmd.is_some();
        Self {
            name: spec.name,
            partition: spec.partition,
            nodes: spec.nodes.to_string(),
            cpus: spec.cpus.to_string(),
            gpus: spec.gpus.to_string(),
            memory: spec.memory_gb.to_string(),
            limit: format!("{:02}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60),
            priority: spec.priority.to_string(),
            gpu_type: spec.gpu_type.unwrap_or_default(),
            directory: spec.working_dir,
            command: spec.command,
            env: spec
                .env
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join("\n"),
            spare: spec.spare,
            checkpoint: spec.checkpoint_cmd.unwrap_or_default(),
            advanced,
            focus_command: true,
            name_touched: false,
            command_touched: false,
            copied: None,
            replacing: None,
            cached_review: None,
        }
    }

    fn set_spare(&mut self, spare: bool) {
        self.spare = spare;
        if matches!(self.partition.as_str(), "main" | "sweep") {
            self.partition = if spare { "sweep" } else { "main" }.into();
        }
        if spare && self.gpus.trim() == "0" {
            self.gpus = "1".into();
        }
        self.cached_review = None;
    }

    fn review_current(&mut self, cli: bool) -> Rc<Review> {
        if let Some(cached) = &self.cached_review
            && cached.cli == cli
        {
            return Rc::clone(&cached.value);
        }
        let value = Rc::new(self.review(cli));
        self.cached_review = Some(CachedReview {
            cli,
            value: Rc::clone(&value),
        });
        value
    }

    fn review(&self, cli: bool) -> Review {
        let mut result = Review::default();
        let errors = &mut result.errors;
        let mut count = |label, input: &str, min: u32| {
            input
                .trim()
                .parse::<u32>()
                .ok()
                .filter(|v| *v >= min)
                .unwrap_or_else(|| {
                    errors.insert(label, format!("Enter {min} or more."));
                    0
                })
        };
        let nodes = count("Nodes", &self.nodes, 1);
        let cpus = count("CPUs", &self.cpus, 1);
        let gpus = count("GPUs", &self.gpus, u32::from(self.spare));
        let memory_gb = count("Memory (GB)", &self.memory, 1);
        let priority = count("Priority", &self.priority, 0);
        let time_limit_secs = parse_duration(&self.limit).unwrap_or_else(|e| {
            errors.insert("Time limit", e.to_string());
            0
        });
        let env = parse_env(&self.env).unwrap_or_else(|e| {
            errors.insert("Environment", e.to_string());
            Default::default()
        });
        let optional = |s: &str| (!s.trim().is_empty()).then(|| s.trim().to_owned());
        let spec = JobSpec {
            name: self.name.trim().to_owned(),
            partition: self.partition.trim().to_owned(),
            command: self.command.trim().to_owned(),
            working_dir: self.directory.trim().to_owned(),
            env,
            nodes,
            cpus,
            gpus,
            memory_gb,
            priority,
            time_limit_secs,
            gpu_type: optional(&self.gpu_type),
            spare: self.spare,
            checkpoint_cmd: optional(&self.checkpoint),
        };
        if spec.name.is_empty() {
            errors.insert("Job name", "Enter a job name.".into());
        } else if spec.name.contains('\0') {
            errors.insert("Job name", "Remove the NUL character from the name.".into());
        }
        if spec.command.is_empty() {
            errors.insert("Command", "Enter the command to run.".into());
        }
        if spec.partition.is_empty() {
            errors.insert("Partition", "Choose a partition.".into());
        } else if spec.partition.contains('\0') {
            errors.insert(
                "Partition",
                "Remove the NUL character from the partition.".into(),
            );
        }
        if spec.gpu_type.is_some() && gpus == 0 {
            errors.insert("GPU type", "Request a GPU or clear the type.".into());
        }
        if spec.working_dir.contains('\0') {
            errors.insert(
                "Working directory",
                "Remove the NUL character from the path.".into(),
            );
        }
        if cli {
            if nodes > 1 {
                errors.insert("Nodes", "Batch accepts one node.".into());
            }
            if priority > 0 {
                errors.insert("Priority", "Use 0 for automatic priority.".into());
            }
            if spec.checkpoint_cmd.is_some() {
                errors.insert(
                    "Checkpoint command",
                    "Leave this blank for purr batch. Handle checkpoints in your program.".into(),
                );
            }
        }
        if !errors.is_empty() {
            if !self.name_touched && self.name.is_empty() {
                errors.remove("Job name");
            }
            if !self.command_touched && self.command.is_empty() {
                errors.remove("Command");
            }
            return result;
        }
        // A complete CLI preview already validates the job and parses its command.
        result.preview = match batch_preview(&spec) {
            Ok(text) => text,
            Err(e) if cli => {
                let message = e.to_string();
                let field = if message.starts_with("Checkpoint") {
                    "Checkpoint command"
                } else if message.contains("GPU model") {
                    "GPU type"
                } else if message.starts_with("Time limit") {
                    "Time limit"
                } else {
                    "Command"
                };
                errors.insert(field, message);
                return result;
            }
            Err(_) => {
                if let Err(e) = spec.validate() {
                    let message = e.to_string();
                    let field = if message.starts_with("Checkpoint") {
                        "Checkpoint command"
                    } else {
                        "Command"
                    };
                    errors.insert(field, message);
                    return result;
                }
                // Show the portable subset without changing the mock request.
                result.mock_only = true;
                batch_preview(&JobSpec {
                    nodes: 1,
                    priority: 0,
                    checkpoint_cmd: None,
                    ..spec.clone()
                })
                .unwrap_or_default()
            }
        };
        if result.preview.contains(['\r', '\n']) {
            result.single_line_preview = Some(result.preview.replace(['\r', '\n'], " "));
        }
        result.spec = Some(spec);
        result
    }

    pub(crate) fn show(
        &mut self,
        ctx: &Context,
        p: Palette,
        templates: &Templates,
        cli: bool,
        busy: bool,
    ) -> Option<SubmitAction> {
        let frame = Frame::NONE
            .fill(p.panel)
            .corner_radius(12)
            .inner_margin(Margin::symmetric(24, 18))
            .stroke((1., p.border_strong));
        let id = Id::new("submit-job");
        Modal::new(id)
            .area(Modal::default_area(id).fade_in(false))
            .frame(frame)
            .backdrop_color(Color32::from_black_alpha(112))
            .show(ctx, |ui| {
                ui.set_width(530.);
                ui.spacing_mut().item_spacing = vec2(16., 16.);
                let mut action = None;
                let mut save = false;
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Submit job").font(semibold(18.)).color(p.text));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.;
                        if busy {
                            ui.disable();
                        }
                        if close_button(ui, p).clicked() {
                            action = Some(SubmitAction::Close);
                        }
                        ui.add_space(6.);
                        save = quiet_button(ui, p, "Save template", 110.)
                            .on_hover_text("Save under the job name. Environment values are stored in plain text.")
                            .clicked();
                        self.templates(ui, p, templates);
                    });
                });
                if save && (!self.name_touched || !self.command_touched) {
                    self.name_touched = true;
                    self.command_touched = true;
                    self.cached_review = None;
                }
                let review = self.review_current(cli);
                let mut scroll = ScrollArea::vertical()
                    .id_salt("submit-fields")
                    .max_height((ctx.content_rect().height() - 190.).clamp(160., 555.))
                    .auto_shrink([false, true]);
                if self.focus_command {
                    scroll = scroll.vertical_scroll_offset(0.);
                }
                let changes = scroll.show(ui, |ui| {
                    if busy {
                        ui.disable();
                    }
                    self.fields(ui, p, &review)
                }).inner;
                rule(ui, p);

                // Use the visible inputs for the footer and actions after any edit this frame.
                let review = if changes {
                    self.cached_review = None;
                    self.review_current(cli)
                } else {
                    review
                };
                if self.replacing != review.spec {
                    self.replacing = None;
                }
                if save && let Some(spec) = &review.spec {
                    if templates.contains_key(&spec.name) {
                        self.replacing = Some(spec.clone());
                    } else {
                        action = Some(SubmitAction::Save(spec.clone()));
                    }
                }
                if let Some(spec) = &self.replacing {
                    let (keep, replace) = ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.;
                        let text = format!("Replace template “{}”?", spec.name);
                        ui.add_sized([284., 32.], Label::new(text).truncate());
                        let keep = quiet_button(ui, p, "Keep existing", 114.).clicked();
                        let replace = button(ui, p, "Replace", true).clicked();
                        (keep, replace)
                    }).inner;
                    if replace {
                        action = self.replacing.take().map(SubmitAction::Save);
                    } else if keep {
                        self.replacing = None;
                    }
                } else {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.;
                        self.preview(ui, p, &review);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let label = if busy { "Submitting…" } else { "Submit job" };
                            let submit = ui.add_enabled_ui(!busy && review.spec.is_some(), |ui| {
                                button(ui, p, label, true)
                            }).inner;
                            if submit.clicked() {
                                action = review.spec.clone().map(SubmitAction::Submit);
                            }
                            let cancel = ui.add_enabled_ui(!busy, |ui| {
                                quiet_button(ui, p, "Cancel", 72.)
                            });
                            if cancel.inner.clicked() {
                                action = Some(SubmitAction::Close);
                            }
                        });
                    });
                }
                action
            })
            .inner
    }

    fn templates(&mut self, ui: &mut Ui, p: Palette, templates: &Templates) {
        let (rect, _) = ui.allocate_exact_size(vec2(111., 32.), Sense::hover());
        let menu = control(ui, p, rect, Some(Icon::Down), "Templates", Kind::Quiet);
        Popup::menu(&menu).gap(4.).show(|ui| {
            ui.set_width(220.);
            ui.spacing_mut().item_spacing.y = 3.;
            if templates.is_empty() {
                ui.label(RichText::new("No saved templates").color(p.secondary));
                return;
            }
            ScrollArea::vertical().max_height(240.).show(ui, |ui| {
                for (name, spec) in templates {
                    if ui
                        .add(egui::Button::selectable(false, name).truncate())
                        .on_hover_text(&spec.command)
                        .clicked()
                    {
                        *self = Self::new(spec.clone());
                        ui.close();
                    }
                }
            });
        });
    }

    fn fields(&mut self, ui: &mut Ui, p: Palette, review: &Review) -> bool {
        ui.spacing_mut().item_spacing = vec2(16., 14.);
        let command = input(
            ui,
            p,
            review,
            "Command",
            &mut self.command,
            "Enter a command, e.g. python train.py --epochs 10",
        );
        if self.focus_command {
            command.request_focus();
            self.focus_command = false;
        }
        let mut changes = command.changed() || (command.lost_focus() && !self.command_touched);
        self.command_touched |= command.lost_focus();
        ui.columns_const(|[left, right]| {
            let name = input(left, p, review, "Job name", &mut self.name, "Name this job");
            changes |= name.changed() || (name.lost_focus() && !self.name_touched);
            self.name_touched |= name.lost_focus();
            changes |= self.partition_picker(right, p, review);
        });
        changes |= self.resources(ui, p, review);
        if review.advanced_error() {
            self.advanced = true;
        }
        if advanced_options(ui, p, self.advanced, self.spare).clicked() && !review.advanced_error()
        {
            self.advanced = !self.advanced;
        }
        if !self.advanced {
            return changes;
        }
        ui.columns_const(|[a, b, c]| {
            changes |= input(a, p, review, "Nodes", &mut self.nodes, "1").changed();
            changes |= input(
                b,
                p,
                review,
                "Priority",
                &mut self.priority,
                "0 for automatic",
            )
            .changed();
            changes |= input(c, p, review, "GPU type", &mut self.gpu_type, "Any model").changed();
        });
        changes |= input(
            ui,
            p,
            review,
            "Working directory",
            &mut self.directory,
            "Current directory",
        )
        .changed();
        ui.columns_const(|[a, b]| {
            changes |= input(
                a,
                p,
                review,
                "Environment",
                &mut self.env,
                "KEY=VALUE  (one per line)",
            )
            .changed();
            changes |= input(
                b,
                p,
                review,
                "Checkpoint command",
                &mut self.checkpoint,
                "Optional",
            )
            .changed();
        });
        if spare_switch(ui, p, self.spare).clicked() {
            self.set_spare(!self.spare);
            changes = true;
        }
        changes
    }

    fn partition_picker(&mut self, ui: &mut Ui, p: Palette, review: &Review) -> bool {
        ui.spacing_mut().item_spacing.y = 6.;
        let id = caption(ui, p, "Partition").id;
        let (rect, hit) = ui.allocate_exact_size(vec2(ui.available_width(), 34.), Sense::click());
        let hit = hit
            .labelled_by(id)
            .on_hover_cursor(CursorIcon::PointingHand);
        hit.widget_info(|| {
            WidgetInfo::labeled(WidgetType::ComboBox, ui.is_enabled(), &self.partition)
        });
        let popup = Popup::from_toggle_button_response(&hit)
            .gap(4.)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside);
        let expanded = popup.is_open();
        let stroke = if expanded || hit.has_focus() {
            p.accent
        } else if hit.hovered() {
            p.border_strong
        } else {
            p.border_subtle
        };
        ui.painter()
            .rect(rect, 6., p.canvas, (1., stroke), StrokeKind::Inside);
        let label = Rect::from_min_max(rect.min + vec2(12., 0.), rect.max - vec2(36., 0.));
        fit(ui, label, &self.partition, mono(12.5), p.text, false);
        let arrow = if expanded { Icon::Up } else { Icon::Down };
        arrow.paint(
            ui.painter(),
            Rect::from_center_size(rect.right_center() - vec2(19., 0.), vec2(16., 16.)),
            p.secondary,
        );
        let changes = popup
            .show(|ui| {
                let old_partition = self.partition.clone();
                ui.set_width(rect.width() - 16.);
                ui.spacing_mut().item_spacing.y = 4.;
                for name in ["main", "sweep"] {
                    if ui
                        .selectable_value(&mut self.partition, name.into(), name)
                        .clicked()
                    {
                        ui.close();
                    }
                }
                ui.separator();
                ui.label(
                    RichText::new("Custom partition")
                        .font(medium(12.))
                        .color(p.secondary),
                );
                let edit = ui.add(
                    TextEdit::singleline(&mut self.partition)
                        .desired_width(f32::INFINITY)
                        .font(mono(12.5)),
                );
                if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    ui.close();
                }
                old_partition != self.partition
            })
            .is_some_and(|result| result.inner);
        if changes {
            self.spare = self.partition == "sweep";
            if self.spare && self.gpus.trim() == "0" {
                self.gpus = "1".into();
            }
        }
        error(ui, p, review, "Partition");
        changes
    }

    fn resources(&mut self, ui: &mut Ui, p: Palette, review: &Review) -> bool {
        let mut changes = false;
        Frame::NONE
            .fill(p.canvas)
            .corner_radius(8)
            .inner_margin(Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 24.;
                ui.columns_const(|[a, b, c, d]| {
                    for (index, (cell, label, value, hint)) in [
                        (a, "CPUs", &mut self.cpus, "8"),
                        (b, "GPUs", &mut self.gpus, "0"),
                        (c, "Memory (GB)", &mut self.memory, "32"),
                        (d, "Time limit", &mut self.limit, "45m"),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let memory = label == "Memory (GB)";
                        cell.spacing_mut().item_spacing.y = 3.;
                        let title = caption(cell, p, if memory { "Memory" } else { label });
                        let edit = cell
                            .add(
                                TextEdit::singleline(value)
                                    .id_salt(label)
                                    .frame(false)
                                    .font(mono(14.))
                                    .text_color(p.text)
                                    .hint_text(hint)
                                    .vertical_align(Align::Center)
                                    .margin(Margin {
                                        left: 0,
                                        right: if memory { 24 } else { 0 },
                                        top: 3,
                                        bottom: 3,
                                    })
                                    .min_size(vec2(0., 26.))
                                    .desired_width(f32::INFINITY),
                            )
                            .labelled_by(title.id);
                        changes |= edit.changed();
                        let r = edit.rect;
                        if index > 0 {
                            cell.painter().vline(
                                r.left() - 12.,
                                title.rect.top()..=r.bottom() - 3.,
                                (1., p.border_strong),
                            );
                        }
                        if memory {
                            cell.painter().text(
                                r.right_center(),
                                Align2::RIGHT_CENTER,
                                "GB",
                                medium(12.),
                                p.secondary,
                            );
                        }
                        if edit.gained_focus() {
                            edit.scroll_to_me(None);
                        }
                        if edit.has_focus() || edit.hovered() || review.errors.contains_key(label) {
                            let color = if review.errors.contains_key(label) {
                                p.danger
                            } else if edit.has_focus() {
                                p.accent
                            } else {
                                p.metadata
                            };
                            cell.painter()
                                .hline(r.x_range(), r.bottom() - 0.5, (1., color));
                        }
                        if label == "Time limit" {
                            edit.on_hover_text("Use 45m, 1h30m or 01:30:00.");
                        }
                        error(cell, p, review, label);
                    }
                });
            });
        changes
    }

    fn preview(&mut self, ui: &mut Ui, p: Palette, review: &Review) {
        let copyable = review.copyable();
        let (rect, hit) = ui.allocate_exact_size(
            vec2(316., 32.),
            if copyable {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        let (text, ink) = if let Some(message) = review.errors.values().next() {
            (message.as_str(), p.danger)
        } else if review.mock_only {
            ("Preview excludes mock-only settings", p.secondary)
        } else if review.preview.is_empty() {
            ("Enter a name and command", p.secondary)
        } else {
            (
                review
                    .single_line_preview
                    .as_deref()
                    .unwrap_or(&review.preview),
                p.secondary,
            )
        };
        let mut field = rect;
        if copyable {
            hit.widget_info(|| {
                WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), "Copy CLI preview")
            });
            if hit.clicked() {
                ui.ctx().copy_text(review.preview.clone());
                self.copied = Some((review.preview.clone(), ui.input(|i| i.time) + 1.5));
                ui.ctx().request_repaint_after_secs(1.5);
            }
            let copied = self.copied.as_ref().is_some_and(|(line, until)| {
                *line == review.preview && ui.input(|i| i.time) < *until
            });
            let icon = if copied { Icon::Check } else { Icon::Clone };
            if hit.hovered() || hit.has_focus() {
                ui.painter().rect_filled(rect, 6., p.hover);
            }
            icon.paint(
                ui.painter(),
                Rect::from_center_size(rect.left_center() + vec2(9., 0.), vec2(15., 15.)),
                if copied {
                    p.ink(Status::Running)
                } else {
                    p.secondary
                },
            );
            field.min.x += 25.;
            let info = if review.spec.as_ref().is_some_and(|s| !s.env.is_empty()) {
                "Copy preview with environment values redacted"
            } else {
                "Copy CLI preview"
            };
            hit.on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_ui(|ui| {
                    ui.set_max_width(ui.spacing().tooltip_width);
                    ui.label(format!(
                        "{}\n\n{}",
                        if copied { "Copied" } else { info },
                        review.preview
                    ));
                });
        } else if review.mock_only {
            hit.on_hover_ui(|ui| {
                ui.set_max_width(ui.spacing().tooltip_width);
                ui.label(format!("Partial CLI preview\n\n{}", review.preview));
            });
        } else {
            hit.on_hover_text(text);
        }
        let font = if review.errors.is_empty() && !review.mock_only {
            mono(11.5)
        } else {
            regular(12.)
        };
        fit(ui, field, text, font, ink, false);
    }
}

fn quiet_button(ui: &mut Ui, p: Palette, label: &str, width: f32) -> Response {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 32.), Sense::hover());
    control(ui, p, rect, None, label, Kind::Quiet)
}

fn advanced_options(ui: &mut Ui, p: Palette, expanded: bool, spare: bool) -> Response {
    let title = "Advanced options";
    let (row, response) = ui.allocate_exact_size(vec2(ui.available_width(), 32.), Sense::click());
    response
        .widget_info(|| WidgetInfo::selected(WidgetType::Button, ui.is_enabled(), expanded, title));
    if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(row, 6, p.hover);
    }
    let center = row.left_center() + vec2(12., 0.);
    let (side, tip) = if expanded {
        (vec2(4., 0.), vec2(0., 2.))
    } else {
        (vec2(0., 4.), vec2(2., 0.))
    };
    ui.painter().add(egui::Shape::line(
        vec![center - tip - side, center + tip, center - tip + side],
        Stroke::new(1.5_f32, p.secondary),
    ));
    ui.painter().text(
        row.left_center() + vec2(28., 0.),
        Align2::LEFT_CENTER,
        title,
        medium(12.5),
        p.text,
    );
    if !expanded {
        let hint = if spare {
            "Guest GPU, environment, checkpoint"
        } else {
            "Nodes, GPU type, environment"
        };
        ui.painter().text(
            row.right_center() - vec2(8., 0.),
            Align2::RIGHT_CENTER,
            hint,
            regular(12.),
            p.muted,
        );
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

fn rule(ui: &mut Ui, p: Palette) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.), Sense::hover());
    ui.painter().rect_filled(rect, 0, p.border_subtle);
}

fn caption(ui: &mut Ui, p: Palette, text: &str) -> Response {
    ui.label(RichText::new(text).font(medium(12.5)).color(p.secondary))
}

fn error(ui: &mut Ui, p: Palette, review: &Review, field: &str) {
    if let Some(message) = review.errors.get(field) {
        ui.add(Label::new(RichText::new(message).font(regular(12.)).color(p.danger)).wrap());
    }
}

fn input(
    ui: &mut Ui,
    p: Palette,
    review: &Review,
    label: &str,
    value: &mut String,
    hint: &str,
) -> Response {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 6.;
        let id = caption(ui, p, label).id;
        let multi = matches!(label, "Command" | "Environment");
        let edit = if multi {
            TextEdit::multiline(value).desired_rows(2).lock_focus(false)
        } else {
            TextEdit::singleline(value).vertical_align(Align::Center)
        };
        let command = label == "Command";
        let font = if command {
            mono(14.)
        } else if label == "Job name" {
            regular(12.5)
        } else {
            mono(12.5)
        };
        let widgets = &mut ui.visuals_mut().widgets;
        for state in [
            &mut widgets.inactive,
            &mut widgets.hovered,
            &mut widgets.active,
        ] {
            state.corner_radius = 6.into();
            state.expansion = 0.;
            state.bg_stroke = Stroke::new(
                1_f32,
                if review.errors.contains_key(label) {
                    p.danger
                } else {
                    p.border_subtle
                },
            );
        }
        if !review.errors.contains_key(label) {
            widgets.hovered.bg_stroke = Stroke::new(1_f32, p.border_strong);
        }
        ui.visuals_mut().selection.stroke = Stroke::new(1_f32, p.accent);
        let insets = if command {
            Margin {
                left: 34,
                right: 12,
                top: 12,
                bottom: 12,
            }
        } else {
            Margin::symmetric(12, 7)
        };
        let hint_font = if command { font.clone() } else { regular(12.5) };
        let response = ui
            .add(
                edit.id_salt(label)
                    .font(font)
                    .background_color(p.canvas)
                    .text_color(p.text)
                    .hint_text(RichText::new(hint).font(hint_font).color(p.muted))
                    .margin(insets)
                    .min_size(vec2(0., if command { 68. } else { 34. }))
                    .desired_width(f32::INFINITY),
            )
            .labelled_by(id);
        if command {
            let center = response.rect.left_top() + vec2(17., 20.);
            ui.painter().line(
                vec![
                    center - vec2(3., 4.),
                    center + vec2(1., 0.),
                    center + vec2(-3., 4.),
                ],
                (
                    1.5,
                    if response.has_focus() {
                        p.accent
                    } else {
                        p.secondary
                    },
                ),
            );
        }
        if response.gained_focus() {
            response.scroll_to_me(None);
        }
        error(ui, p, review, label);
        response
    })
    .inner
}

pub(crate) fn close_button(ui: &mut Ui, p: Palette) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(28., 28.), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), "Close"));
    if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(rect, 6, p.hover);
    }
    for sign in [-1., 1.] {
        let d = vec2(5., sign * 5.);
        ui.painter()
            .line_segment([rect.center() - d, rect.center() + d], (1.5, p.secondary));
    }
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text("Close (Esc)")
}

fn spare_switch(ui: &mut Ui, p: Palette, enabled: bool) -> Response {
    let title = "Run as a GPU guest";
    let (row, response) = ui.allocate_exact_size(vec2(ui.available_width(), 28.), Sense::click());
    response.widget_info(|| {
        WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), enabled, title)
    });
    let track = Rect::from_center_size(row.left_center() + vec2(17., 0.), vec2(34., 20.));
    let color = if enabled { p.button } else { p.border_strong };
    ui.painter().rect_filled(track, 10, color);
    if response.has_focus() || response.hovered() {
        ui.painter()
            .rect_stroke(track.expand(2.), 12, (1., p.accent), StrokeKind::Outside);
    }
    let knob = track.left_center() + vec2(if enabled { 24. } else { 10. }, 0.);
    ui.painter()
        .circle_filled(knob, 7., if enabled { p.button_text } else { p.text });
    ui.painter().text(
        row.left_center() + vec2(44., 0.),
        Align2::LEFT_CENTER,
        title,
        medium(12.5),
        p.text,
    );
    ui.painter().text(
        row.right_center(),
        Align2::RIGHT_CENTER,
        if enabled {
            "Owner can reclaim the card"
        } else {
            "Uses a lending GPU’s spare capacity"
        },
        regular(12.),
        if enabled { p.accent_text } else { p.secondary },
    );
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(
            "Use a lending partition's spare GPU capacity. The owner can reclaim the card.",
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> JobSpec {
        JobSpec {
            name: "train".into(),
            command: "python 'train model.py'".into(),
            env: [("LABEL".into(), "session=A".into())].into(),
            ..JobSpec::default()
        }
    }

    #[test]
    fn loaded_draft_preserves_the_request_and_redacts_preview_values() {
        let spec = example();
        let form = SubmitForm::new(spec.clone());
        assert!(form.advanced);
        let review = form.review(true);
        assert_eq!(review.spec, Some(spec));
        assert!(review.preview.contains("LABEL="));
        assert!(!review.preview.contains("session=A"));
        assert!(review.copyable());
    }

    #[test]
    fn partial_and_incomplete_previews_cannot_be_copied() {
        let mut form = SubmitForm::new(JobSpec::default());
        let blank = form.review(true);
        assert!(blank.preview.is_empty() && !blank.copyable());
        form.command_touched = true;
        let touched = form.review(true);
        assert!(touched.errors.contains_key("Command"));
        assert!(!touched.errors.contains_key("Job name"));
        let mut mock = SubmitForm::new(example());
        mock.priority = "75".into();
        let review = mock.review(false);
        assert!(review.mock_only && !review.copyable());
        assert!(review.spec.is_some());
    }

    #[test]
    fn copy_uses_the_complete_redacted_preview_even_when_text_is_truncated() {
        use egui::{Event, Modifiers, OutputCommand, PointerButton, RawInput, pos2};

        let ctx = Context::default();
        super::super::theme::fonts(&ctx);
        let mut form = SubmitForm::new(JobSpec {
            command: "printf 'first line\nsecond line'".into(),
            ..example()
        });
        let review = form.review_current(true);
        assert!(review.preview.contains('\n'));
        assert!(
            review
                .single_line_preview
                .as_deref()
                .is_some_and(|text| !text.contains('\n'))
        );
        let pos = pos2(36., 22.);
        let mut render = |events| {
            let input = RawInput {
                events,
                ..Default::default()
            };
            ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    form.preview(ui, Palette::new(false), &review);
                });
            })
        };
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        render(vec![Event::PointerMoved(pos)]);
        render(vec![button(true)]);
        let copied = render(vec![button(false)]).platform_output.commands;
        assert!(copied.iter().any(|event| matches!(event,
            OutputCommand::CopyText(text) if text == &review.preview && !text.contains("session=A"))));
    }

    #[test]
    fn unchanged_frames_reuse_review_and_edits_invalidate_it_in_the_same_frame() {
        use egui::{Event, RawInput};

        let ctx = Context::default();
        super::super::theme::fonts(&ctx);
        let templates = Templates::new();
        let mut form = SubmitForm::new(JobSpec {
            command: "printf ready".into(),
            ..example()
        });
        let render = |form: &mut SubmitForm, events| {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1240., 900.))),
                events,
                ..Default::default()
            };
            drop(ctx.run(raw, |ctx| {
                assert!(
                    form.show(ctx, Palette::new(false), &templates, true, false)
                        .is_none()
                );
            }));
        };
        render(&mut form, vec![]);
        let original = form.review_current(true);
        render(&mut form, vec![]);
        assert!(original.spec.is_some());
        assert!(Rc::ptr_eq(&original, &form.review_current(true)));

        render(&mut form, vec![Event::Text("'".into())]);
        let edited = form.review_current(true);
        assert!(!Rc::ptr_eq(&original, &edited));
        assert!(edited.spec.is_none());
        assert_eq!(edited.errors["Command"], "Command has an unmatched quote.");
        render(&mut form, vec![]);
        assert!(Rc::ptr_eq(&edited, &form.review_current(true)));
    }

    #[test]
    fn review_does_not_cross_scheduler_modes_or_template_loads() {
        let mut form = SubmitForm::new(JobSpec {
            nodes: 2,
            ..example()
        });
        let mock = form.review_current(false);
        assert!(mock.mock_only && mock.spec.is_some());
        let cli = form.review_current(true);
        assert!(cli.spec.is_none() && cli.errors.contains_key("Nodes"));
        assert!(!Rc::ptr_eq(&mock, &cli));

        // Template selection replaces the complete form and its cached result.
        let replacement = example();
        form = SubmitForm::new(replacement.clone());
        let loaded = form.review_current(true);
        assert_eq!(loaded.spec.as_ref(), Some(&replacement));
        assert!(loaded.copyable());
    }

    #[test]
    fn simple_drafts_are_quiet_and_hidden_errors_are_detectable() {
        let mut form = SubmitForm::new(JobSpec::default());
        assert!(!form.advanced);
        assert!(!form.review(false).advanced_error());
        form.priority = "oops".into();
        assert!(form.review(false).advanced_error());
        form.priority = "0".into();
        form.env = "missing-value".into();
        assert!(form.review(false).advanced_error());
    }

    #[test]
    fn invalid_imported_text_points_to_the_field_to_fix() {
        let mut spec = example();
        spec.name = "name\0".into();
        spec.partition = "main\0".into();
        let form = SubmitForm::new(spec);
        let review = form.review(true);
        assert!(review.spec.is_none());
        assert!(review.errors.contains_key("Job name"));
        assert!(review.errors.contains_key("Partition"));
        assert!(!review.errors.contains_key("Command"));
    }

    #[test]
    fn guest_toggle_and_validation_apply_before_submitting() {
        let mut form = SubmitForm::new(example());
        form.set_spare(true);
        let spec = form.review(true).spec.unwrap();
        assert!(spec.spare && spec.gpus == 1 && spec.partition == "sweep");
        form.limit = "45m".into();
        form.priority = "17".into();
        let live = form.review(true);
        assert!(live.spec.is_none() && live.errors.contains_key("Priority"));
        let mock = form.review(false);
        assert!(mock.mock_only);
        assert_eq!(mock.spec.unwrap().time_limit_secs, 2700);
        form.cpus.clear();
        form.env = "BAD-KEY=x".into();
        let invalid = form.review(false);
        assert!(invalid.spec.is_none());
        assert!(invalid.errors.contains_key("CPUs"));
        assert!(invalid.errors.contains_key("Environment"));
    }
}
