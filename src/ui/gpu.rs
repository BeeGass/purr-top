use super::{queue::Queue, *};
use egui::{Id, ScrollArea, UiBuilder};
use purr_top::{model::GpuSlot, templates::Settings};
use theme::mono;

const OWNER_Y: f32 = 51.;
const GUEST_Y: f32 = 72.;
const IDLE_Y: f32 = 93.;

impl Queue {
    pub(super) fn gpus(
        &self,
        ui: &mut Ui,
        p: Palette,
        s: &Settings,
        bounds: Rect,
    ) -> Option<Action> {
        let mut strip = ui.new_child(UiBuilder::new().id_salt("gpus").max_rect(bounds));
        strip.set_clip_rect(bounds.intersect(ui.clip_rect()));
        let paint = strip.painter();
        paint.rect_filled(bounds, 0., p.bar);
        paint.hline(
            bounds.x_range(),
            bounds.bottom() - 0.5,
            (1., p.border_subtle),
        );
        let cards = &self.data.gpus;
        if cards.is_empty() {
            let message = match &self.data.gpu_error {
                Some(error) => error.as_str(),
                None if self.data.synced.is_none() => "Waiting for GPU data…",
                None => "No GPUs reported by this scheduler.",
            };
            let line = bounds.shrink2(vec2(20., 0.));
            if fit(&strip, line, message, medium(12.5), p.secondary, false) {
                strip
                    .interact(line, Id::new("gpu-error"), Sense::hover())
                    .on_hover_text(message);
            }
            return None;
        }

        // Keep the row labels in view when the device columns scroll.
        let x = bounds.left() + 16.;
        let y = bounds.top();
        Icon::Gpu.paint(paint, area(x, y + 9., 16., 16.), p.secondary);
        for (label, offset, color) in [
            ("GPU", 17., None),
            ("Owner", OWNER_Y, Some(p.status(Status::Running))),
            ("Guest", GUEST_Y, Some(p.status(Status::Guest))),
            ("Idle", IDLE_Y, None),
        ] {
            if let Some(color) = color {
                paint.rect_filled(area(x + 2., y + offset - 2., 12., 4.), 1., color);
            }
            paint.text(
                pos2(x + 22., y + offset),
                Align2::LEFT_CENTER,
                label,
                medium(12.),
                p.secondary,
            );
        }
        let mut lanes = bounds;
        lanes.min.x += 88.;
        lanes.max.x -= 8.;
        paint.vline(
            lanes.left() - 0.5,
            y + 9.0..=y + 101.,
            (1., p.border_subtle),
        );
        let mut columns = strip.new_child(UiBuilder::new().max_rect(lanes));
        columns.set_clip_rect(lanes.intersect(strip.clip_rect()));
        let width = (lanes.width() / cards.len() as f32).clamp(142., 260.);
        ScrollArea::horizontal()
            .auto_shrink([false, false])
            .animated(!s.reduced_motion)
            .show_viewport(&mut columns, |ui, viewport| {
                let span = width * cards.len() as f32;
                let (content, _) = ui.allocate_exact_size(vec2(span, 104.), Sense::hover());
                let first = (viewport.left() / width).floor() as usize;
                let last = (viewport.right() / width).ceil() as usize;
                let mut action = None;
                for i in first..last.min(cards.len()) {
                    let left = content.left() + i as f32 * width;
                    let cell = area(left, y, width, (bounds.height() - 1.).max(0.));
                    let card = &cards[i];
                    if i > 0 && cards[i - 1].node != card.node {
                        ui.painter()
                            .vline(left - 0.5, y + 9.0..=y + 101., (1., p.border_subtle));
                    }
                    if let Some(job) = self.gpu_lane(ui, p, s, cell, card) {
                        action = Some(Action::Inspect(job));
                    }
                }
                action
            })
            .inner
    }

    fn gpu_lane(
        &self,
        ui: &Ui,
        p: Palette,
        s: &Settings,
        cell: Rect,
        card: &GpuSlot,
    ) -> Option<String> {
        let id = Id::new(("gpu", &card.node, card.index));
        let paint = ui.painter();
        if self.selected.as_ref().is_some_and(|job| {
            card.owner_job.as_ref() == Some(job) || card.guest_job.as_ref() == Some(job)
        }) {
            paint.rect_filled(cell, 0., p.selected);
        }
        let x = cell.left() + 11.;
        let y = cell.top();
        let w = cell.width() - 22.;
        let address = format!("{}:{}", card.node, card.index);
        let model_width = (w * 0.3).max(34.);
        let mut name = area(x, y + 7., w - model_width - 4., 20.);
        let title = paint.layout_no_wrap(address.clone(), mono(12.), p.text);
        if title.size().x <= name.width() {
            paint.galley(
                name.left_center() - vec2(0., title.size().y / 2.),
                title,
                p.text,
            );
        } else {
            // A long host name must not hide the physical device index.
            let index = paint.text(
                name.right_center(),
                Align2::RIGHT_CENTER,
                format!(":{}", card.index),
                mono(12.),
                p.text,
            );
            name.max.x = index.left();
            if name.width() > 10. {
                fit(ui, name, &card.node, mono(12.), p.text, false);
            }
        }
        fit(
            ui,
            area(x + w - model_width, y + 7., model_width, 20.),
            &card.model,
            mono(11.),
            p.secondary,
            true,
        );

        let owner = card.owner_util_pct;
        let guest = card.guest_util_pct;
        if card.measured {
            let smooth = |role: &str, value: f32| {
                ui.ctx().animate_value_with_time(
                    id.with(role),
                    value / 100.,
                    if s.reduced_motion { 0. } else { 0.24 },
                )
            };
            track(
                ui,
                area(x, y + 31., w, 6.),
                p,
                smooth("owner", owner),
                smooth("guest", guest),
                p.status(Status::Running),
            );
        } else {
            paint.text(
                pos2(x, y + 34.),
                Align2::LEFT_CENTER,
                "No sample",
                medium(11.),
                p.muted,
            );
        }
        let lending = if card.lend_enabled {
            "enabled"
        } else {
            "not observed"
        };
        ui.interact(area(x, y, w, 40.), id, Sense::hover())
            .on_hover_text(format!("{address} · {}\nLending {lending}", card.model));

        let mut open = None;
        for (role, offset, job, percent, status) in [
            ("Owner", OWNER_Y, &card.owner_job, owner, Status::Running),
            ("Guest", GUEST_Y, &card.guest_job, guest, Status::Guest),
        ] {
            let row = area(x, y + offset - 10., w, 20.);
            if let Some(job) = job {
                let label = format!("Inspect {role} job #{job} on {address}");
                let hit = ui
                    .interact(row, id.with((role, job)), Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(&label);
                hit.widget_info(|| WidgetInfo::labeled(WidgetType::Link, true, &label));
                let active = self.selected.as_ref() == Some(job);
                let hot = hit.hovered() || hit.has_focus();
                if hot {
                    paint.rect_filled(row.expand2(vec2(4., 0.)), 3., p.hover);
                }
                if hit.has_focus() {
                    paint.rect_stroke(
                        row.expand2(vec2(4., 0.)),
                        3.,
                        (1., p.accent),
                        StrokeKind::Inside,
                    );
                }
                if hit.clicked() {
                    open = Some(job.clone());
                }
                let ink = if active || hot { p.accent_text } else { p.text };
                fit(
                    ui,
                    area(x, row.top(), w - 36., 20.),
                    &format!("#{job}"),
                    mono(12.),
                    ink,
                    false,
                );
            } else if card.measured && percent > 0. {
                paint.text(
                    row.left_center(),
                    Align2::LEFT_CENTER,
                    "Unknown",
                    medium(11.5),
                    p.muted,
                );
            } else {
                if status == Status::Running && card.guest_job.is_none() && guest == 0. {
                    paint.text(
                        row.left_center(),
                        Align2::LEFT_CENTER,
                        if card.measured { "Available" } else { "No job" },
                        medium(11.5),
                        p.secondary,
                    );
                }
                continue;
            }
            let value = if !card.measured {
                "—".into()
            } else if percent > 0. && percent < 1. {
                "<1%".into()
            } else {
                format!("{percent:.0}%")
            };
            paint.text(
                row.right_center(),
                Align2::RIGHT_CENTER,
                value,
                mono(11.5),
                p.ink(status),
            );
        }
        let idle = match card.idle_secs {
            _ if !card.idle_measured => "—".into(),
            t @ 0..=59 => format!("{t}s"),
            t @ 60..=3599 => format!("{}m", t / 60),
            t @ 3600..=86399 => format!("{}h", t / 3600),
            t => format!("{}d", t / 86400),
        };
        fit(
            ui,
            area(x, y + IDLE_Y - 10., w, 20.),
            &idle,
            mono(11.5),
            p.muted,
            false,
        );
        open
    }
}
