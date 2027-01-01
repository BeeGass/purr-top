//! One serial mutation queue, replaceable reads and a coalesced event signal.
//! An unavailable scheduler cannot delay settings writes or keyboard input.
use std::{sync::Arc, thread, time::Duration};

use anyhow::{Context, Result};
use futures_util::StreamExt;
use purr_top::{
    client::PurrClient,
    model::*,
    monitor::{Feed, READ_TIMEOUT, Reader, next_delay},
    templates::{Settings, Store, Templates},
};
use tokio::{
    runtime::Runtime,
    sync::{Notify, mpsc, oneshot, watch},
    time::{Instant as Timer, sleep, sleep_until, timeout},
};

use crate::inspector::{self, Inspector, Worker};
pub(crate) use purr_top::monitor::Snapshot;

type Client = Arc<dyn PurrClient>;
type Detail = Result<Arc<JobDetail>, String>;
const MIN_REFRESH: Duration = Duration::from_millis(250);
const SAVE_QUIET_PERIOD: Duration = Duration::from_millis(160);

pub(crate) enum Command {
    Cancel(String),
    Undo,
    Rerun(String),
    Clone(String),
    Submit(JobSpec),
}

pub(crate) enum Update {
    Reclaimed(String, i64),
    #[cfg(target_os = "linux")]
    Inspect(String),
    Action(Result<Outcome>),
    Saved(Result<()>),
    SettingsError(String),
}

pub(crate) enum Outcome {
    Cancelled(String),
    Restored(Option<String>),
    Submitted { id: String, name: String },
    Reran(String),
    Draft(Box<JobSpec>),
}

pub(crate) struct Backend {
    pub(crate) feed: watch::Receiver<Feed>,
    pub(crate) rx: mpsc::Receiver<Update>,
    pub(crate) commands: mpsc::Sender<Command>,
    pub(crate) inspect: Inspector<Detail>,
    pub(crate) refresh: Arc<Notify>,
    pub(crate) save: mpsc::Sender<Templates>,
    preferences: watch::Sender<Settings>,
    refresh_period: watch::Sender<Duration>,
    detail_period: watch::Sender<Duration>,
    runtime: Option<Runtime>,
    writer: Option<(oneshot::Sender<()>, thread::JoinHandle<()>)>,
}

#[derive(Clone)]
struct Out {
    ctx: egui::Context,
    tx: mpsc::Sender<Update>,
}

impl Out {
    async fn send(&self, update: Update) {
        match self.tx.send(update).await {
            Ok(()) => self.ctx.request_repaint(),
            Err(mpsc::error::SendError(Update::Saved(Err(e)))) => {
                eprintln!("Could not save templates during shutdown. {e:#}");
            }
            Err(mpsc::error::SendError(Update::SettingsError(error))) => {
                eprintln!("{error}");
            }
            Err(_) => {}
        }
    }
}

impl Backend {
    pub(crate) fn start(
        ctx: egui::Context,
        client: Client,
        store: Option<Store>,
        settings: &Settings,
        mode: crate::Mode,
    ) -> Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .thread_name("purr-io")
            .build()?;
        let (tx, rx) = mpsc::channel(32);
        let out = Out { ctx, tx };
        let refresh = Arc::new(Notify::new());
        let news = Arc::new(Notify::new());
        let (commands, actions) = mpsc::channel(8);
        let (inspect, selected) = inspector::channel();
        let (save, writes) = mpsc::channel(2);
        let (refresh_secs, detail_secs) = settings.intervals();
        let (refresh_period, refresh_rx) = watch::channel(Duration::from_secs(refresh_secs));
        let (detail_period, detail_rx) = watch::channel(Duration::from_secs(detail_secs));
        let (preferences, settings) = watch::channel(settings.clone());
        let (stop, stopping) = oneshot::channel();
        let (publish, feed) = watch::channel(Feed::default());
        #[cfg(target_os = "linux")]
        if store.is_some() {
            let clicks = out.clone();
            runtime.spawn(purr_top::panel::listen(
                mode,
                feed.clone(),
                settings.clone(),
                move |id| {
                    if clicks.tx.try_send(Update::Inspect(id)).is_ok() {
                        clicks.ctx.request_repaint();
                    }
                },
            ));
        }
        #[cfg(not(target_os = "linux"))]
        let _ = mode;
        runtime.spawn(snapshots(
            client.clone(),
            publish,
            out.ctx.clone(),
            refresh.clone(),
            news.clone(),
            refresh_rx,
        ));
        runtime.spawn(events(client.clone(), news, out.clone()));
        runtime.spawn(details(
            client.clone(),
            selected,
            detail_rx,
            out.ctx.clone(),
        ));
        runtime.spawn(run_commands(client, actions, out.clone(), refresh.clone()));
        // File sync must not occupy a scheduler worker. This thread owns the
        // write queue and can finish even when a live backend stops answering.
        let handle = runtime.handle().clone();
        let writer = thread::Builder::new()
            .name("purr-storage".into())
            .spawn(move || {
                handle.block_on(save_files(
                    writes,
                    settings,
                    stopping,
                    out,
                    |templates| {
                        store
                            .as_ref()
                            .context("No configuration directory")?
                            .save_templates(templates)
                    },
                    |settings| {
                        if let Some(store) = &store {
                            store.save_settings(settings)?;
                        }
                        Ok(())
                    },
                ));
            })?;
        Ok(Self {
            feed,
            rx,
            commands,
            inspect,
            refresh,
            save,
            preferences,
            refresh_period,
            detail_period,
            runtime: Some(runtime),
            writer: Some((stop, writer)),
        })
    }

    /// Apply the saved schedule at startup without writing the file back.
    pub(crate) fn cadence(&self, settings: &Settings) {
        let (refresh, detail) = settings.intervals();
        for (sender, seconds) in [
            (&self.refresh_period, refresh),
            (&self.detail_period, detail),
        ] {
            let next = Duration::from_secs(seconds);
            if *sender.borrow() != next {
                sender.send_replace(next);
            }
        }
    }

    pub(crate) fn preferences(&self, settings: &Settings) {
        self.cadence(settings);
        self.persist(settings);
    }

    // The last frame includes the final window geometry. Use the same writer
    // as interactive changes so an older write cannot race the final save.
    pub(crate) fn persist(&self, settings: &Settings) {
        self.preferences.send_replace(settings.clone());
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        // No more frames will read updates. Unblock a writer that is waiting
        // to report a result before asking it to drain the remaining writes.
        self.rx.close();
        if let Some((stop, writer)) = self.writer.take() {
            // Closing this channel also asks the writer to flush.
            drop(stop);
            if writer.join().is_err() {
                eprintln!("Local storage worker stopped unexpectedly.");
            }
        }
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

async fn save_files(
    mut writes: mpsc::Receiver<Templates>,
    mut preferences: watch::Receiver<Settings>,
    mut stop: oneshot::Receiver<()>,
    out: Out,
    write: impl Fn(&Templates) -> Result<()>,
    write_settings: impl Fn(&Settings) -> Result<()>,
) {
    let save_latest = |settings: &mut watch::Receiver<Settings>| {
        // Release the watch guard before filesystem I/O. Otherwise the UI's
        // next send_replace would block until the fsync finished.
        let latest = settings.borrow_and_update().clone();
        write_settings(&latest)
    };
    let mut dirty = false;
    loop {
        tokio::select! {
            biased;
            _ = &mut stop => break,
            changed = preferences.changed() => {
                if changed.is_err() { break; }
                dirty = true;
            }
            next = writes.recv() => {
                let Some(templates) = next else { break };
                out.send(Update::Saved(write(&templates))).await;
            }
            _ = sleep(SAVE_QUIET_PERIOD), if dirty => {
                dirty = false;
                if let Err(e) = save_latest(&mut preferences) {
                    out.send(Update::SettingsError(format!("Could not save settings. {e:#}"))).await;
                }
            }
        }
    }
    // Do not wait for cloned senders or unfilled permits at shutdown.
    writes.close();
    while let Ok(templates) = writes.try_recv() {
        out.send(Update::Saved(write(&templates))).await;
    }
    if (dirty || preferences.has_changed().unwrap_or(false))
        && let Err(e) = save_latest(&mut preferences)
    {
        eprintln!("Could not save settings during shutdown. {e:#}");
    }
}

async fn run_commands(
    client: Client,
    mut actions: mpsc::Receiver<Command>,
    out: Out,
    wake: Arc<Notify>,
) {
    while let Some(command) = actions.recv().await {
        if out.tx.is_closed() {
            return;
        }
        let result = match command {
            Command::Cancel(id) => client.cancel_job(&id).await.map(|_| Outcome::Cancelled(id)),
            Command::Undo => client
                .undo_last_cancel()
                .await
                .map(|job| Outcome::Restored(job.map(|record| record.id))),
            Command::Rerun(id) => client
                .rerun_job(&id)
                .await
                .map(|job| Outcome::Reran(job.id)),
            Command::Clone(id) => timeout(READ_TIMEOUT, client.get_spec(&id))
                .await
                .context("Job specification timed out")
                .and_then(|r| r)
                .map(|spec| Outcome::Draft(Box::new(spec))),
            Command::Submit(spec) => client.submit_job(spec).await.map(|job| Outcome::Submitted {
                id: job.id,
                name: job.name,
            }),
        };
        let changed = !matches!(
            result,
            Ok(Outcome::Draft(_) | Outcome::Restored(None)) | Err(_)
        );
        out.send(Update::Action(result)).await;
        if changed {
            wake.notify_one();
        }
    }
}

async fn events(client: Client, wake: Arc<Notify>, out: Out) {
    loop {
        if let Ok(mut stream) = client.stream_events().await {
            while let Some(Ok(event)) = stream.next().await {
                if event.kind == "gpu_reclaimed" && !event.job_id.is_empty() {
                    out.send(Update::Reclaimed(event.job_id, event.timestamp))
                        .await;
                }
                wake.notify_one();
                tokio::task::consume_budget().await;
            }
        }
        // Keep polling during an event-stream outage or on older CLI versions.
        sleep(Duration::from_secs(5)).await;
    }
}

async fn snapshots(
    client: Client,
    publish: watch::Sender<Feed>,
    ctx: egui::Context,
    wake: Arc<Notify>,
    news: Arc<Notify>,
    mut period: watch::Receiver<Duration>,
) {
    let mut failures = 0u32;
    let mut reader = Reader::default();
    loop {
        let result = reader.read(client.as_ref()).await;
        let backoff = next_delay(Duration::ZERO, result.is_err(), &mut failures);
        publish.send_modify(|feed| feed.update(result));
        ctx.request_repaint();
        next_snapshot(backoff, &wake, &news, &mut period).await;
    }
}

/// Recompute the next deadline relative to the last read. Changing a preference
/// neither discards an in-flight result nor restarts the current wait.
async fn wait_interval(period: &mut watch::Receiver<Duration>, last: Timer, backoff: Duration) {
    loop {
        let until = last + (*period.borrow_and_update()).max(backoff);
        tokio::select! {
            _ = sleep_until(until) => return,
            changed = period.changed() => if changed.is_err() {
                sleep_until(until).await;
                return;
            }
        }
    }
}

async fn next_snapshot(
    backoff: Duration,
    wake: &Notify,
    news: &Notify,
    period: &mut watch::Receiver<Duration>,
) {
    // A noisy event feed cannot defeat offline backoff. Manual refresh
    // and mutation receipts can still trigger an early retry.
    let last = Timer::now();
    sleep(MIN_REFRESH).await;
    tokio::select! {
        _ = wake.notified() => {},
        _ = news.notified(), if backoff.is_zero() => {},
        _ = wait_interval(period, last, backoff) => {},
    }
}

async fn details(
    client: Client,
    mut selected: Worker<Detail>,
    mut period: watch::Receiver<Duration>,
    ctx: egui::Context,
) {
    loop {
        let Some(request) = selected.start() else {
            if selected.changed().await.is_err() {
                return;
            }
            continue;
        };
        tokio::select! {
            biased;
            changed = selected.changed() => if changed.is_err() { return },
            result = timeout(READ_TIMEOUT, client.get_section(&request.id, request.scope)) => {
                let detail = result.context("Job details timed out").and_then(|r| r)
                    .map(Arc::new).map_err(|e| format!("{e:#}"));
                selected.finish(request, detail);
                ctx.request_repaint();
                tokio::select! {
                    changed = selected.changed() => if changed.is_err() { return },
                    _ = wait_interval(&mut period, Timer::now(), Duration::ZERO) => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::FutureExt;
    use purr_top::client::{EventStream, MockPurrClient};

    struct BlockingDetail {
        mock: MockPurrClient,
        blocked_id: String,
        started: Arc<Notify>,
        cancelled: tokio::sync::Mutex<Option<oneshot::Sender<()>>>,
    }

    #[async_trait::async_trait]
    impl PurrClient for BlockingDetail {
        async fn list_jobs(&self, filter: JobFilter) -> Result<Vec<JobRecord>> {
            self.mock.list_jobs(filter).await
        }

        async fn get_job(&self, id: &str) -> Result<JobDetail> {
            if id == self.blocked_id {
                // The sender closes only when the in-flight read is dropped.
                let _cancelled_when_dropped = self
                    .cancelled
                    .lock()
                    .await
                    .take()
                    .context("The blocked detail was requested twice")?;
                self.started.notify_one();
                return std::future::pending().await;
            }
            self.mock.get_job(id).await
        }

        async fn list_gpus(&self) -> Result<Vec<GpuSlot>> {
            self.mock.list_gpus().await
        }

        async fn submit_job(&self, spec: JobSpec) -> Result<JobRecord> {
            self.mock.submit_job(spec).await
        }

        async fn cancel_job(&self, id: &str) -> Result<()> {
            self.mock.cancel_job(id).await
        }

        async fn undo_last_cancel(&self) -> Result<Option<JobRecord>> {
            self.mock.undo_last_cancel().await
        }

        async fn rerun_job(&self, id: &str) -> Result<JobRecord> {
            self.mock.rerun_job(id).await
        }

        async fn stream_events(&self) -> Result<EventStream> {
            self.mock.stream_events().await
        }
    }

    fn output() -> (Out, mpsc::Receiver<Update>) {
        let (tx, rx) = mpsc::channel(1);
        (
            Out {
                ctx: egui::Context::default(),
                tx,
            },
            rx,
        )
    }

    #[tokio::test(start_paused = true)]
    async fn shutdown_flushes_accepted_writes_without_waiting_for_permits() -> Result<()> {
        let (save, writes) = mpsc::channel(3);
        let _outstanding = save.reserve().await?;
        for name in ["first", "last"] {
            save.send(Templates::from([(name.to_string(), JobSpec::default())]))
                .await?;
        }
        let (out, mut rx) = output();
        assert!(
            out.tx
                .try_send(Update::SettingsError(String::new()))
                .is_ok()
        );
        rx.close();
        let (stop, stopping) = oneshot::channel();
        stop.send(()).unwrap();
        let written = std::cell::RefCell::new(Vec::new());
        let (_config, preferences) = watch::channel(Settings::default());
        let worker = save_files(
            writes,
            preferences,
            stopping,
            out,
            |templates| {
                written.borrow_mut().extend(templates.keys().cloned());
                Ok(())
            },
            |_| panic!("startup must not overwrite settings"),
        );
        timeout(Duration::from_secs(1), worker).await?;
        assert!(save.is_closed());
        assert_eq!(written.into_inner(), ["first", "last"]);
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn settings_are_coalesced_and_the_latest_geometry_wins_on_exit() -> Result<()> {
        let (_templates, writes) = mpsc::channel(1);
        let (tx, preferences) = watch::channel(Settings::default());
        let (stop, stopping) = oneshot::channel();
        let (out, _rx) = output();
        let written = std::cell::RefCell::new(Vec::new());
        let worker = save_files(
            writes,
            preferences,
            stopping,
            out,
            |_| panic!("unexpected template write"),
            |settings| {
                written.borrow_mut().push(settings.clone());
                Ok(())
            },
        );
        tokio::pin!(worker);
        let mut current = Settings {
            light: true,
            ..Settings::default()
        };
        tx.send_replace(current.clone());
        assert!(worker.as_mut().now_or_never().is_none());
        tokio::time::advance(SAVE_QUIET_PERIOD / 2).await;
        current.utc = true;
        tx.send_replace(current.clone());
        assert!(worker.as_mut().now_or_never().is_none());
        tokio::time::advance(SAVE_QUIET_PERIOD / 2 + Duration::from_millis(5)).await;
        assert!(worker.as_mut().now_or_never().is_none());
        assert!(written.borrow().is_empty());
        tokio::time::advance(SAVE_QUIET_PERIOD / 2).await;
        assert!(worker.as_mut().now_or_never().is_none());
        assert_eq!(written.borrow().as_slice(), std::slice::from_ref(&current));
        let final_frame = Settings {
            size: [1400., 800.],
            ..current.clone()
        };
        tx.send_replace(final_frame.clone());
        stop.send(()).unwrap();
        timeout(Duration::from_secs(1), worker).await?;
        assert_eq!(&*written.borrow(), &[current, final_frame]);
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn settings_failure_uses_its_own_notification_and_does_not_stop_the_writer() {
        let (templates, writes) = mpsc::channel(1);
        let (tx, preferences) = watch::channel(Settings::default());
        let (stop, stopping) = oneshot::channel();
        let (out, mut rx) = output();
        let worker = tokio::spawn(save_files(
            writes,
            preferences,
            stopping,
            out,
            |_| Ok(()),
            |_| anyhow::bail!("read-only file"),
        ));
        tx.send_replace(Settings::default());
        assert!(
            matches!(rx.recv().await, Some(Update::SettingsError(e)) if e.contains("read-only file"))
        );
        templates.send(Templates::default()).await.unwrap();
        assert!(matches!(rx.recv().await, Some(Update::Saved(Ok(())))));
        stop.send(()).unwrap();
        worker.await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn changing_poll_period_retimes_the_wait_from_the_last_read() {
        for (old, new) in [(10, 2), (2, 5)] {
            let (tx, mut period) = watch::channel(Duration::from_secs(old));
            let last = Timer::now();
            let wait = wait_interval(&mut period, last, Duration::ZERO);
            tokio::pin!(wait);
            assert!(wait.as_mut().now_or_never().is_none());
            tokio::time::advance(Duration::from_secs(1)).await;
            let expected = Duration::from_secs(new);
            tx.send_replace(expected);
            wait.await;
            assert!((expected..=expected + Duration::from_millis(5)).contains(&last.elapsed()));
        }
    }

    #[tokio::test]
    async fn drop_with_live_senders_and_selected_job_returns() -> Result<()> {
        let backend = Backend::start(
            egui::Context::default(),
            Arc::new(MockPurrClient::default()),
            None,
            &Settings::default(),
            crate::Mode::Mock,
        )?;
        backend
            .inspect
            .select(Some("48223"), purr_top::client::DetailScope::Overview);
        let sender = backend.save.clone();
        drop(backend);
        assert!(sender.is_closed());
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn stale_detail_cannot_block_a_new_selection_or_exit() -> Result<()> {
        let mock = MockPurrClient::default();
        let jobs = mock.list_jobs(JobFilter::default()).await?;
        let started = Arc::new(Notify::new());
        let (cancelled, dropped) = oneshot::channel();
        let client = Arc::new(BlockingDetail {
            mock,
            blocked_id: jobs[0].id.clone(),
            started: started.clone(),
            cancelled: tokio::sync::Mutex::new(Some(cancelled)),
        });
        let ctx = egui::Context::default();
        let repaint = Arc::new(Notify::new());
        ctx.set_request_repaint_callback({
            let repaint = repaint.clone();
            move |_| repaint.notify_one()
        });
        let deadline = Duration::from_secs(1);
        let (mut selector, selected) = inspector::channel();
        let scope = purr_top::client::DetailScope::Overview;
        selector.select(Some(&jobs[0].id), scope);
        let (_interval, period) = watch::channel(Duration::from_secs(2));
        let task = tokio::spawn(details(client, selected, period, ctx));
        timeout(deadline, started.notified()).await?;
        assert!(selector.receive().is_none());

        selector.select(Some(&jobs[1].id), scope);
        assert!(timeout(deadline, dropped).await?.is_err());
        timeout(deadline, repaint.notified()).await?;
        let Some(Ok(detail)) = selector.receive() else {
            anyhow::bail!("Missing latest job")
        };
        assert_eq!(detail.record.id, jobs[1].id);
        drop(selector);
        timeout(deadline, task).await??;
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn events_coalesce_and_respect_backoff_but_manual_refresh_works() {
        let (wake, news) = (Notify::new(), Notify::new());
        let (_interval, mut period) = watch::channel(Duration::from_secs(1));
        for _ in 0..100 {
            news.notify_one();
        }
        let start = tokio::time::Instant::now();
        next_snapshot(Duration::from_secs(16), &wake, &news, &mut period).await;
        // Tokio rounds each sleep to its timer resolution.
        let slack = Duration::from_millis(5);
        let backoff = Duration::from_secs(16);
        assert!((backoff..=backoff + slack).contains(&start.elapsed()));
        wake.notify_one();
        let start = tokio::time::Instant::now();
        next_snapshot(Duration::from_secs(16), &wake, &news, &mut period).await;
        assert!((MIN_REFRESH..=MIN_REFRESH + slack).contains(&start.elapsed()));
        let start = tokio::time::Instant::now();
        next_snapshot(Duration::ZERO, &wake, &news, &mut period).await;
        assert!((MIN_REFRESH..=MIN_REFRESH + slack).contains(&start.elapsed()));
        assert!(news.notified().now_or_never().is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn actions_are_serial_and_drafts_do_not_refresh_the_queue() -> Result<()> {
        let client = Arc::new(MockPurrClient::default());
        let jobs = client.list_jobs(JobFilter::default()).await?;
        let id = jobs
            .iter()
            .find(|r| r.state.is_active())
            .unwrap()
            .id
            .clone();
        let (out, mut rx) = output();
        let (tx, commands) = mpsc::channel(3);
        let wake = Arc::new(Notify::new());
        let task = tokio::spawn(run_commands(client, commands, out, wake.clone()));
        assert!(tx.try_send(Command::Clone(id.clone())).is_ok());
        assert!(matches!(
            rx.recv().await,
            Some(Update::Action(Ok(Outcome::Draft(_))))
        ));
        assert!(wake.notified().now_or_never().is_none());
        assert!(tx.try_send(Command::Cancel(id.clone())).is_ok());
        assert!(tx.try_send(Command::Undo).is_ok());
        drop(tx);
        assert!(
            matches!(rx.recv().await, Some(Update::Action(Ok(Outcome::Cancelled(i)))) if i == id)
        );
        assert!(
            matches!(rx.recv().await, Some(Update::Action(Ok(Outcome::Restored(Some(r))))) if r == id)
        );
        task.await?;
        assert!(wake.notified().now_or_never().is_some());
        Ok(())
    }
}
