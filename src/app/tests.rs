//! Exercise the same input path as a native window, without a display or daemon.
use super::*;
use egui::{Event, FullOutput, PointerButton, Pos2, RawInput, Rect, Shape, pos2};
use purr_top::{client::MockPurrClient, model::JobState, monitor::Snapshot};
use std::sync::Arc;

const WIDTH: f32 = 1240.;

#[test]
fn panel_inspection_preserves_filters_and_does_not_discard_drafts() {
    let mut window = Window::new();
    window.app.queue.filter.search = "resnet".into();
    window.app.queue.reindex(true);
    window.app.inspect_on_arrival = Some("48223".into());
    window.frame(vec![]);
    assert!(window.app.queue.drawer_open);
    assert_eq!(window.app.queue.selected.as_deref(), Some("48223"));
    assert_eq!(window.app.queue.filter.search, "resnet");
    window.app.act(&window.ctx, Action::New);
    window.app.inspect_on_arrival = Some("48222".into());
    window.frame(vec![]);
    assert!(window.app.modal.is_some());
    assert_eq!(window.app.queue.selected.as_deref(), Some("48223"));
}

struct Window {
    ctx: Context,
    app: App,
}

impl Window {
    fn new() -> Self {
        let ctx = Context::default();
        let settings = Settings {
            reduced_motion: true,
            ..Settings::default()
        };
        let backend = Backend::start(
            ctx.clone(),
            Arc::new(MockPurrClient::default()),
            None,
            &settings,
            Mode::Mock,
        )
        .expect("start mock worker");
        // Keep the first update unread for the normal UI polling path.
        let mut feed = backend.feed.clone();
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(feed.changed())
            .unwrap();
        let app = App::new(
            &ctx,
            Mode::Mock,
            backend,
            settings,
            Templates::new(),
            vec![],
        );
        let mut window = Self { ctx, app };
        window.frame(vec![]);
        window
    }

    fn frame(&mut self, events: Vec<Event>) -> FullOutput {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(WIDTH, 780.))),
            events,
            ..Default::default()
        };
        ui::test_frame(&self.ctx, input, |ui| self.app.render(ui))
    }

    fn press(&mut self, key: Key, text: &str) {
        let event = |pressed| Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let mut events = vec![event(true)];
        if !text.is_empty() {
            events.push(Event::Text(text.into()));
        }
        self.frame(events);
        self.frame(vec![event(false)]);
    }

    // Exercise a key between receipts. A full frame could legitimately
    // replace the test error with a successful background refresh.
    fn key_only(&mut self, key: Key) {
        self.ctx.begin_pass(RawInput {
            events: vec![Event::Key {
                key,
                physical_key: Some(key),
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
            ..Default::default()
        });
        self.app.keyboard(&self.ctx);
        self.ctx.end_pass().textures_delta.clear();
    }

    fn click(&mut self, pos: Pos2) {
        // Hover first so the row's transient controls participate in hit testing.
        self.frame(vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            self.frame(vec![Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }]);
        }
    }

    fn label_center(&mut self, label: &str) -> Pos2 {
        self.frame(vec![])
            .shapes
            .iter()
            .find_map(|s| {
                let Shape::Text(text) = &s.shape else {
                    return None;
                };
                (text.galley.text() == label).then(|| text.pos + text.galley.size() * 0.5)
            })
            .unwrap_or_else(|| panic!("missing rendered label {label}"))
    }

    fn job_id(&self, row: usize) -> String {
        let queue = &self.app.queue;
        queue.data.jobs[queue.visible[row]].id.clone()
    }

    fn confirming(&self, id: &str) -> bool {
        let queue = &self.app.queue;
        queue
            .data
            .jobs
            .iter()
            .any(|job| job.id == id && queue.is_confirming(job))
    }

    fn choose_cancel(&mut self, cell: Pos2) {
        self.click(pos2(WIDTH - 26., cell.y));
        self.frame(vec![]);
        let cancel = self.label_center("Cancel job");
        self.click(cancel);
    }

    fn choose(&mut self, text: &str) {
        let center = self.label_center(text);
        self.click(center);
        self.frame(vec![]);
    }

    fn gear(&mut self) {
        self.click(pos2(WIDTH - 156., 26.));
        self.frame(vec![]);
        assert_eq!(self.app.page, Some(Section::Appearance));
    }
}

#[test]
fn gear_changes_appearance_without_losing_inspection_or_filter() {
    let mut w = Window::new();
    w.choose("Active");
    w.press(Key::J, "j");
    w.press(Key::Enter, "");
    let id = w.app.queue.selected.clone();
    let filter = w.app.queue.filter.clone();
    w.gear();
    assert!(!w.app.settings.light);
    w.choose("Warm Paper");
    assert!(w.app.settings.light && w.app.applied.0);
    w.choose("System");
    assert!(w.app.settings.follow_system);
    w.choose("Warm Graphite");
    assert!(!w.app.settings.follow_system && !w.app.settings.light);
    w.choose("Back to jobs");
    assert!(w.app.page.is_none() && w.app.queue.drawer_open);
    assert_eq!(w.app.queue.selected, id);
    assert_eq!(w.app.queue.filter, filter);
}

#[test]
fn desktop_settings_shortcut_and_keyboard_preview_do_not_send_job_actions() {
    let mut w = Window::new();
    let command = Modifiers {
        command: true,
        ctrl: true,
        ..Modifiers::NONE
    };
    let event = |pressed| Event::Key {
        key: Key::Comma,
        physical_key: Some(Key::Comma),
        modifiers: command,
        pressed,
        repeat: false,
    };
    w.frame(vec![event(true)]);
    w.frame(vec![event(false)]);
    assert_eq!(w.app.page, Some(Section::Appearance));
    w.choose("Shortcuts");
    assert_eq!(w.app.page, Some(Section::Keyboard));
    w.press(Key::G, "g");
    w.press(Key::N, "n");
    assert!(w.app.modal.is_none() && !w.app.queue.busy && !w.app.settings.gpu_strip);
    w.press(Key::Escape, "");
    assert!(w.app.page.is_none());
}

#[test]
fn only_system_mode_tracks_the_reported_desktop_appearance() {
    let mut w = Window::new();
    w.gear();
    let desktop = |w: &mut Window, theme| {
        let input = RawInput {
            system_theme: theme,
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(WIDTH, 780.))),
            ..Default::default()
        };
        drop(ui::test_frame(&w.ctx, input, |ui| w.app.render(ui)));
        w.app.applied.0
    };
    assert!(!desktop(&mut w, Some(egui::Theme::Light)));
    w.choose("System");
    assert!(desktop(&mut w, Some(egui::Theme::Light)));
    assert!(!desktop(&mut w, Some(egui::Theme::Dark)));
    w.choose("Warm Paper");
    w.choose("System");
    assert!(desktop(&mut w, None));
}

#[test]
fn new_job_defaults_change_the_draft_and_reset_only_the_selected_section() {
    let mut w = Window::new();
    w.gear();
    w.choose("Warm Paper");
    w.choose("New jobs");
    let y = w.label_center("CPUs").y;
    w.click(pos2(1070., y));
    assert_eq!(w.app.settings.defaults.cpus, 9);
    w.choose("Open job form");
    assert!(w.app.modal.is_some() && w.app.page.is_none());
    assert!(!w.app.queue.busy);
    w.press(Key::Escape, "");
    w.gear();
    w.choose("New jobs");
    w.choose("Reset");
    assert_eq!(w.app.settings.defaults.cpus, 8);
    assert!(w.app.settings.light);
}

#[test]
fn table_and_monitoring_controls_apply_from_the_page() {
    let mut w = Window::new();
    w.gear();
    w.choose("Job table");
    w.choose("Compact");
    assert_eq!(
        w.app.settings.density,
        purr_top::templates::Density::Compact
    );
    w.choose("Time limit bars");
    w.choose("Show seconds");
    assert!(!w.app.settings.progress_bars && w.app.settings.show_seconds);
    w.choose("Monitoring");
    w.choose("5 s");
    w.choose("UTC");
    w.choose("Follow new log lines");
    assert!(w.app.settings.utc && !w.app.settings.follow_logs);
    assert_eq!(w.app.settings.refresh_secs, 5);
    w.choose("Back to jobs");
    assert!(w.app.settings.gpu_strip);
}

#[test]
fn search_consumes_slash_and_suppresses_shortcuts_until_escape() {
    let mut w = Window::new();
    w.press(Key::Slash, "/");
    assert!(w.ctx.memory(|m| m.has_focus(Id::unique(SEARCH))));
    assert!(w.app.queue.filter.search.is_empty());
    for (key, text) in [(Key::N, "n"), (Key::G, "g"), (Key::J, "j")] {
        w.press(key, text);
    }
    assert_eq!(w.app.queue.filter.search, "ngj");
    assert!(w.app.queue.selected.is_none());
    assert!(w.app.modal.is_none());
    assert!(!w.app.settings.gpu_strip);
    w.press(Key::Escape, "");
    assert!(!w.ctx.memory(|m| m.has_focus(Id::unique(SEARCH))));
    w.press(Key::G, "g");
    assert!(w.app.settings.gpu_strip);
    w.press(Key::G, "g");
    assert!(!w.app.settings.gpu_strip);
}

#[test]
fn new_job_is_modal_and_escape_discards_the_draft() {
    let mut w = Window::new();
    let jobs = w.app.queue.visible.len();
    w.press(Key::N, "n");
    assert!(w.app.modal.is_some());
    w.press(Key::G, "g");
    w.press(Key::J, "j");
    assert!(!w.app.settings.gpu_strip);
    assert!(w.app.queue.selected.is_none());
    w.press(Key::Escape, "");
    assert!(w.app.modal.is_none());
    assert!(!w.app.queue.busy);
    assert_eq!(w.app.queue.visible.len(), jobs);
}

#[test]
fn moving_selection_updates_open_inspection_and_escape_preserves_selection() {
    let mut w = Window::new();
    let first = w.job_id(0);
    let second = w.job_id(1);
    w.press(Key::ArrowDown, "");
    assert_eq!(w.app.queue.selected.as_ref(), Some(&first));
    w.press(Key::J, "j");
    assert_eq!(w.app.queue.selected.as_ref(), Some(&second));
    w.press(Key::Enter, "");
    assert!(w.app.queue.drawer_open);
    assert_eq!(w.app.backend.inspect.selected().as_ref(), Some(&second));
    w.press(Key::ArrowUp, "");
    assert_eq!(w.app.backend.inspect.selected().as_ref(), Some(&first));
    w.press(Key::K, "k");
    assert_eq!(w.app.queue.selected_index(), Some(0));
    w.press(Key::Escape, "");
    assert!(!w.app.queue.drawer_open);
    assert!(w.app.backend.inspect.selected().is_none());
    assert_eq!(w.app.queue.selected.as_ref(), Some(&first));
}

#[test]
fn keyboard_at_queue_edge_preserves_current_inspection() {
    let mut w = Window::new();
    let first = w.job_id(0);
    w.app.queue.selected = Some(first.clone());
    w.app.queue.drawer_open = true;
    w.app.detail_error = Some("Could not read job details".into());
    w.key_only(Key::ArrowUp);
    assert_eq!(w.app.queue.selected.as_deref(), Some(first.as_str()));
    assert_eq!(
        w.app.detail_error.as_deref(),
        Some("Could not read job details")
    );
    assert!(w.app.backend.inspect.selected().is_none());
}

#[test]
fn action_menu_after_filter_change_drops_the_previous_jobs_error() {
    let mut w = Window::new();
    let (first, second) = (w.job_id(0), w.job_id(1));
    w.app.inspect(first);
    w.app.detail_error = Some("Previous job unavailable".into());
    w.app.queue.filter.search = second.clone();
    w.app.queue.reindex(true);
    assert!(w.app.queue.selected_index().is_none());
    w.key_only(Key::Period);
    assert_eq!(w.app.queue.selected.as_ref(), Some(&second));
    assert!(w.app.detail_error.is_none());
    assert!(Popup::is_any_open(&w.ctx));
}

#[test]
fn inspecting_the_same_row_again_invalidates_its_outstanding_read() {
    let mut w = Window::new();
    let first = w.job_id(0);
    w.app.inspect(first.clone());
    w.frame(vec![]);
    assert_eq!(w.app.backend.inspect.selected().as_ref(), Some(&first));
    w.key_only(Key::Enter);
    assert!(w.app.backend.inspect.selected().is_none());
    w.frame(vec![]);
    assert_eq!(w.app.backend.inspect.selected().as_ref(), Some(&first));
}

#[test]
fn hovered_cancel_requires_confirmation_and_keep_does_not_inspect_or_cancel() {
    let mut w = Window::new();
    let id = w.job_id(0);
    let cell = w.label_center(&format!("#{id}"));
    w.choose_cancel(cell);
    assert!(w.confirming(&id));
    assert!(!w.app.queue.drawer_open);
    assert!(!w.app.queue.busy);
    let keep = w.label_center("Keep");
    w.click(keep);
    assert!(!w.confirming(&id));
    assert!(!w.app.queue.drawer_open);
    assert!(!w.app.queue.busy);
    assert!(w.app.toasts.is_empty());
    w.click(cell);
    assert!(w.app.queue.drawer_open);
    assert_eq!(w.app.queue.selected.as_ref(), Some(&id));
}

#[test]
fn refresh_invalidates_cancellation_of_finished_or_replaced_submissions() {
    for finished in [false, true] {
        let mut w = Window::new();
        let job_id = w.job_id(0);
        w.app.act(&w.ctx, Action::AskCancel(job_id.clone()));
        assert!(w.confirming(&job_id));
        let mut jobs = w.app.queue.data.jobs.clone();
        let job = jobs.iter_mut().find(|job| job.id == job_id).unwrap();
        if finished {
            job.state = JobState::Completed;
        } else {
            job.submitted_at += 1;
        }
        w.app.queue.replace(Arc::new(Snapshot {
            jobs,
            ..Default::default()
        }));
        assert!(!w.confirming(&job_id));
        w.app.act(&w.ctx, Action::Cancel(job_id));
        assert!(!w.app.queue.busy);
    }
}

#[test]
fn toast_button_and_shortcut_each_restore_only_a_confirmed_cancellation() {
    for by_key in [false, true] {
        let mut w = Window::new();
        let id = w.job_id(1);
        let cell = w.label_center(&format!("#{id}"));
        w.choose_cancel(cell);
        let confirm = w.label_center("Confirm");
        w.click(confirm);
        let deadline = Instant::now() + Duration::from_secs(5);
        while w.app.queue.busy {
            assert!(Instant::now() < deadline);
            w.frame(vec![]);
        }
        assert!(
            w.app
                .toasts
                .iter()
                .any(|t| t.undo && t.text == format!("Cancelled #{id}"))
        );
        if by_key {
            w.press(Key::U, "u");
        } else {
            w.frame(vec![]);
            let undo = w.label_center("Undo");
            w.click(undo);
        }
        while w.app.queue.busy {
            assert!(Instant::now() < deadline);
            w.frame(vec![]);
        }
        assert!(w.app.toasts.iter().all(|t| !t.undo));
        assert!(
            w.app
                .toasts
                .iter()
                .any(|t| t.text == format!("Restored #{id}"))
        );
    }
}

#[test]
fn expired_undo_does_not_dispatch() {
    let mut w = Window::new();
    w.app.toast("Cancelled #1".into(), true, false);
    w.app.toasts.front_mut().unwrap().expires = Instant::now();
    w.press(Key::U, "u");
    assert!(w.app.toasts.is_empty() && !w.app.queue.busy);
}

#[test]
fn escape_handles_search_before_inspection_and_keeps_pending_submissions() {
    let mut w = Window::new();
    w.press(Key::Enter, "");
    w.press(Key::Slash, "/");
    w.press(Key::Escape, "");
    assert!(w.app.queue.drawer_open);
    w.press(Key::Escape, "");
    assert!(!w.app.queue.drawer_open);
    w.press(Key::N, "n");
    w.app.queue.busy = true;
    w.press(Key::Escape, "");
    assert!(w.app.modal.is_some());
    let cancel = w.label_center("Cancel");
    w.click(cancel);
    assert!(w.app.modal.is_some());
}

#[test]
fn undo_stays_available_until_a_reply_or_expiry() {
    let mut w = Window::new();
    w.app.toast("Cancelled #42".into(), true, false);
    w.app.queue.busy = true;
    w.press(Key::U, "u");
    assert!(w.app.toasts.iter().any(|t| t.undo));
    w.app.queue.busy = false;
    w.app.act(&w.ctx, Action::Undo);
    assert!(w.app.toasts.iter().any(|t| t.undo));
}

#[test]
fn view_presets_and_filters_work_via_their_visible_controls() {
    let mut w = Window::new();
    let view = w.label_center("View");
    w.click(view);
    w.frame(vec![]);
    let compact = w.label_center("Compact");
    w.click(compact);
    assert!(w.app.settings.gpu_strip && w.app.settings.row_actions);
    assert!(w.app.settings.hidden.is_empty());
    w.press(Key::Escape, "");
    w.frame(vec![]);
    let filter = w.label_center("Filter");
    w.click(filter);
    w.frame(vec![]);
    // Use the popup's label, since there are also "Guest" labels in job rows.
    let guest = w
        .frame(vec![])
        .shapes
        .iter()
        .find_map(|s| {
            let Shape::Text(t) = &s.shape else {
                return None;
            };
            (t.galley.text() == "Guest" && t.pos.x > 800.).then(|| t.pos + vec2(5., 5.))
        })
        .unwrap();
    w.click(guest);
    assert_eq!(w.app.queue.visible.len(), 3);
}

#[test]
fn scope_totals_and_jobs_share_the_same_search_and_partition() {
    let mut w = Window::new();
    w.app.queue.filter.partition = Some("sweep".into());
    w.app.queue.reindex(true);
    let running = w.label_center("Active");
    w.click(running);
    assert_eq!(w.app.queue.visible.len(), 3);
    assert!(w.app.queue.visible.iter().all(|&i| {
        let job = &w.app.queue.data.jobs[i];
        job.status() == purr_top::model::Status::Guest && job.partition == "sweep"
    }));
    w.press(Key::Slash, "/");
    w.press(Key::L, "lin");
    w.press(Key::Escape, "");
    assert_eq!(w.app.queue.visible.len(), 1);
    let all = w.label_center("All jobs");
    w.click(all);
    let names: Vec<_> = w
        .app
        .queue
        .visible
        .iter()
        .map(|i| w.app.queue.data.jobs[*i].name.as_str())
        .collect();
    assert_eq!(names, ["sweep-lr-07", "decode-probe", "trace-prefill"]);
}

#[test]
fn sharing_link_and_gpu_lane_target_the_right_job() {
    let mut w = Window::new();
    let linked = w.label_center("Lends to #48221");
    w.click(linked);
    assert_eq!(w.app.queue.selected.as_deref(), Some("48221"));
    assert!(w.app.queue.drawer_open);
    w.press(Key::Escape, "");
    w.press(Key::G, "g");
    let owner = w.label_center("#48223");
    assert!(owner.y < 205.);
    w.click(owner);
    assert_eq!(w.app.queue.selected.as_deref(), Some("48223"));
}

#[test]
fn keyboard_action_menu_is_job_specific_and_requires_confirmation() {
    let mut w = Window::new();
    w.press(Key::J, "j");
    let job = w.job_id(0);
    w.press(Key::Period, ".");
    assert!(Popup::is_any_open(&w.ctx));
    w.press(Key::ArrowUp, "");
    w.press(Key::Enter, "");
    assert!(w.confirming(&job));
    assert!(!w.app.queue.busy);
    w.press(Key::Escape, "");
    assert!(!w.confirming(&job));
    assert!(!w.app.queue.busy);
}
