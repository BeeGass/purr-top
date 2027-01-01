//! Opt-in smoke test of the actual native wgpu surface, including minimum geometry.
use super::*;
use egui::{Event, ViewportCommand};
use purr_top::model::JobSpec;
use purr_top::{client::MockPurrClient, templates::Density};
use std::{path::PathBuf, sync::Arc};
use winit::platform::x11::EventLoopBuilderExtX11;

const SCENES: &[&str] = &[
    "spacious",
    "paper",
    "standard",
    "compact",
    "appearance",
    "preferences-paper",
    "preferences-table",
    "monitoring",
    "new-jobs",
    "keys",
    "overview",
    "lending",
    "timeline",
    "logs",
    "submit",
    "advanced",
    "minimum",
    "narrow-settings",
    "narrow-keys",
    "narrow-detail",
    "narrow-submit",
    "customize",
    "filter",
    "actions",
    "empty",
    "confirm",
    "undo",
    "mark",
];

struct Gallery {
    app: App,
    failure: tokio::sync::watch::Sender<Option<String>>,
    folder: PathBuf,
    scene: usize,
    frames: u32,
    pending: bool,
    since: Instant,
}

impl Gallery {
    fn prepare(&mut self, ctx: &Context) {
        let a = &mut self.app;
        match SCENES[self.scene] {
            "paper" => a.settings.light = true,
            "standard" => {
                a.settings.light = false;
                a.settings.preset(Density::Standard);
            }
            "compact" => a.settings.preset(Density::Compact),
            "appearance" | "narrow-settings" => a.page = Some(Section::Appearance),
            "preferences-paper" => {
                a.settings.light = true;
                a.settings.accent = purr_top::templates::Accent::Blue;
            }
            "preferences-table" => {
                a.settings.light = false;
                a.settings.accent = purr_top::templates::Accent::Amber;
                a.page = Some(Section::Table);
            }
            "monitoring" => a.page = Some(Section::Monitoring),
            "new-jobs" => a.page = Some(Section::Submission),
            "keys" | "narrow-keys" => a.page = Some(Section::Keyboard),
            "overview" | "narrow-detail" => {
                a.page = None;
                a.settings.preset(Density::Spacious);
                a.inspect("48222".into());
            }
            "lending" => a.inspect("48223".into()),
            "submit" => {
                a.act(ctx, Action::Close);
                a.act(ctx, Action::New);
            }
            "advanced" | "narrow-submit" => {
                a.act(ctx, Action::Close);
                let draft = JobSpec {
                    name: "resnet-eval".into(),
                    command: "python -m tasks.resnet_eval --seed 17".into(),
                    working_dir: "/work/noah/experiments".into(),
                    env: [("OMP_NUM_THREADS".into(), "8".into())].into(),
                    gpus: 1,
                    gpu_type: Some("H100".into()),
                    ..JobSpec::default()
                };
                a.modal = Some(SubmitForm::new(draft));
            }
            "minimum" => {
                a.modal = None;
                ctx.send_viewport_cmd(ViewportCommand::InnerSize(Settings::MIN_SIZE.into()));
            }
            "customize" => {
                a.modal = None;
                ctx.send_viewport_cmd(ViewportCommand::InnerSize([1240., 780.].into()));
            }
            "filter" | "actions" => Popup::close_all(ctx),
            "empty" => {
                Popup::close_all(ctx);
                a.queue.filter.search = "no matches".into();
                a.queue.reindex(true);
            }
            "confirm" => {
                a.queue.filter.search.clear();
                a.queue.reindex(true);
                a.act(ctx, Action::AskCancel("48222".into()));
            }
            "undo" => a.act(ctx, Action::Cancel("48222".into())),
            _ => {}
        }
    }
}
impl eframe::App for Gallery {
    fn raw_input_hook(&mut self, _ctx: &Context, raw: &mut egui::RawInput) {
        let target = match SCENES.get(self.scene).copied() {
            Some("customize") => Some((1188., 76.)),
            Some("filter") => Some((1094., 76.)),
            Some("actions") => Some((1215., 158.)),
            Some("timeline") => Some((1026., 204.)),
            Some("logs") => Some((1152., 204.)),
            Some(_) | None => None,
        };
        if let Some(pos) = target
            .map(egui::Pos2::from)
            .filter(|_| (3..=5).contains(&self.frames))
        {
            raw.events.push(Event::PointerMoved(pos));
            if self.frames > 3 {
                raw.events.push(Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: self.frames == 4,
                    modifiers: Modifiers::NONE,
                });
            }
        } else {
            raw.events.push(Event::PointerGone);
        }
    }

    fn ui(&mut self, root: &mut egui::Ui, _: &mut eframe::Frame) {
        let ctx = &root.ctx().clone();
        let capture = Id::unique("native-gallery-image");
        if let Some(img) = ctx.data_mut(|d| d.remove_temp::<Arc<egui::ColorImage>>(capture)) {
            let png = self.folder.join(format!("{}.png", SCENES[self.scene]));
            let mark;
            let image = if SCENES[self.scene] == "mark" {
                mark = img.region_by_pixels([0, 0], [128, 128]);
                &mark
            } else {
                img.as_ref()
            };
            if let Err(error) = image::save_buffer(
                png,
                image.as_raw(),
                image.width() as u32,
                image.height() as u32,
                image::ColorType::Rgba8,
            ) {
                self.failure.send_replace(Some(format!(
                    "Could not save {}. {error}",
                    SCENES[self.scene]
                )));
                ctx.send_viewport_cmd(ViewportCommand::Close);
                return;
            }
            self.pending = false;
            self.scene += 1;
            self.frames = 0;
        }
        if self.scene == SCENES.len() {
            self.failure.send_replace(None);
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        if self.frames == 0 {
            self.since = Instant::now();
            self.prepare(ctx);
        }
        if SCENES[self.scene] == "mark" {
            let paint = ctx.debug_painter();
            let p = Palette::new(false);
            let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(128., 128.))
                / ctx.pixels_per_point();
            paint.rect_filled(rect, 0., p.canvas);
            crate::ui::icons::Icon::Cat.paint(
                &paint,
                rect.shrink(11. / ctx.pixels_per_point()),
                p.accent,
            );
        } else {
            self.app.render(root);
        }
        self.frames += 1;
        if self.frames > 12
            && self.since.elapsed() > Duration::from_millis(350)
            && !self.pending
            && self.app.queue.data.synced.is_some()
            && (!self.app.queue.drawer_open || self.app.detail.is_some())
        {
            let repaint = ctx.clone();
            ctx.send_viewport_cmd(ViewportCommand::Screenshot(egui::ScreenshotCallback::new(
                move |image| {
                    repaint.data_mut(|d| d.insert_temp(capture, image));
                    repaint.request_repaint();
                },
            )));
            self.pending = true;
        }
        ctx.request_repaint_after(Duration::from_millis(25));
    }
}

#[test]
#[ignore = "owner=desktop requires X11 and a wgpu adapter, run by the native gallery check"]
fn render_native_gallery() -> anyhow::Result<()> {
    let folder = PathBuf::from(
        std::env::var_os("PURR_TOP_SCREENSHOTS")
            .ok_or_else(|| anyhow::anyhow!("Set PURR_TOP_SCREENSHOTS"))?,
    );
    std::fs::create_dir_all(&folder)?;
    let (failure, errors) = tokio::sync::watch::channel(Some(
        "Gallery closed before all captures were saved".to_owned(),
    ));
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1240., 780.]),
        event_loop_builder: Some(Box::new(|b| {
            b.with_any_thread(true);
        })),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    eframe::run_native(
        "purr-top gallery",
        options,
        Box::new(|cc| {
            let settings = Settings::default();
            let backend = Backend::start(
                cc.egui_ctx.clone(),
                Arc::new(MockPurrClient::default()),
                None,
                &settings,
                Mode::Mock,
            )?;
            let app = App::new(
                &cc.egui_ctx,
                Mode::Mock,
                backend,
                settings,
                Templates::new(),
                vec![],
            );
            Ok(Box::new(Gallery {
                app,
                failure,
                folder,
                scene: 0,
                frames: 0,
                pending: false,
                since: Instant::now(),
            }))
        }),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))?;
    if let Some(error) = errors.borrow().as_ref() {
        anyhow::bail!("{error}");
    }
    Ok(())
}
