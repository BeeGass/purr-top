//! An in-memory scheduler. Reads and event subscriptions share one monotonic
//! clock, so opening another drawer or subscriber never speeds up the queue.
use std::cmp::Reverse;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use tokio::sync::broadcast;
use tokio::time::Instant;

use super::{EventStream, PurrClient};
use crate::model::*;

const NODES: [&str; 4] = ["orion-01", "orion-02", "lyra-01", "lyra-02"];
const CPUS_PER_NODE: u32 = 64;
const FIRST_ID: usize = 48200;

/// Deterministic in-memory scheduler seeded with an example cluster.
#[derive(Clone)]
pub struct MockPurrClient(Arc<Mutex<Cluster>>);

struct Cluster {
    jobs: Vec<JobDetail>,
    cards: Vec<GpuSlot>,
    cancelled: Option<usize>,
    requeue: Option<(usize, u64)>,
    events: broadcast::Sender<JobEvent>,
    start: Instant,
    now: i64,
    tick: u64,
}

impl Default for MockPurrClient {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(Cluster::seeded())))
    }
}

impl MockPurrClient {
    fn cluster(&self) -> Result<MutexGuard<'_, Cluster>> {
        let mut cluster = self
            .0
            .lock()
            .map_err(|_| anyhow::anyhow!("Mock scheduler stopped"))?;
        cluster.advance();
        Ok(cluster)
    }
}

enum Placement {
    Cpu(usize),
    Card(usize),
    Guest(usize),
}

impl Cluster {
    fn seeded() -> Self {
        use JobState::*;
        use Placement::*;
        let mut cluster = Self {
            jobs: Vec::new(),
            cards: (0..8)
                .map(|i| GpuSlot {
                    node: NODES[i / 2].into(),
                    index: (i % 2) as u32,
                    model: if i < 4 { "H100" } else { "A100" }.into(),
                    owner_job: None,
                    guest_job: None,
                    measured: true,
                    owner_util_pct: 0.0,
                    guest_util_pct: 0.0,
                    idle_measured: true,
                    idle_secs: 0,
                    lend_enabled: true,
                })
                .collect(),
            cancelled: None,
            requeue: None,
            events: broadcast::channel(256).0,
            start: Instant::now(),
            now: Utc::now().timestamp(),
            tick: 0,
        };
        // Newest first. Durations are minutes. Each pair of cards shares a node.
        let seeds = [
            ("embed-corpus", "maya", Running, Card(0), 16, 96, 38, 120),
            ("resnet-eval", "noah", Pending, Card(1), 8, 32, 0, 90),
            ("sweep-lr-07", "lin", Running, Guest(0), 4, 16, 12, 45),
            ("tokenize-wiki", "aria", Running, Cpu(2), 24, 64, 23, 30),
            ("rank-ablation", "sam", Reclaimed, Guest(1), 4, 16, 16, 60),
            (
                "vision-finetune",
                "noah",
                Running,
                Card(1),
                16,
                128,
                84,
                120,
            ),
            ("nightly-index", "eli", Completed, Cpu(3), 12, 48, 18, 30),
            ("attention-bench", "maya", Pending, Card(2), 8, 32, 0, 60),
            ("sweep-wd-12", "sam", Running, Guest(2), 4, 16, 24, 45),
            ("score-checkpoint", "aria", Running, Card(2), 12, 64, 57, 90),
            ("decode-probe", "lin", Preempted, Guest(5), 4, 16, 8, 30),
            ("prepare-shards", "eli", Running, Cpu(3), 32, 128, 43, 60),
            ("compile-kernels", "maya", Failed, Cpu(1), 8, 16, 5, 20),
            ("contrastive-v3", "aria", Running, Card(3), 16, 96, 62, 180),
            ("bench-fp16", "lin", Cancelled, Card(4), 8, 32, 9, 60),
            ("audio-align", "noah", Running, Card(4), 8, 48, 96, 120),
            ("sweep-dropout", "eli", Running, Guest(5), 4, 16, 13, 60),
            ("cross-encoder", "sam", Running, Card(5), 12, 64, 133, 240),
            ("verify-splits", "maya", Completed, Cpu(2), 4, 8, 6, 15),
            ("trace-prefill", "lin", Reclaimed, Guest(4), 4, 16, 11, 60),
            ("segment-tiles", "aria", Running, Card(6), 8, 32, 104, 180),
            ("build-manifest", "noah", Completed, Cpu(0), 4, 8, 16, 30),
            ("rerank-v2", "sam", Completed, Card(2), 8, 32, 56, 90),
            ("export-weights", "eli", Completed, Cpu(3), 8, 32, 21, 30),
        ];
        for (i, (name, user, state, placement, cpus, memory_gb, elapsed, limit)) in
            seeds.into_iter().enumerate().rev()
        {
            let (node, card, spare) = match placement {
                Cpu(n) => (n, None, false),
                Card(c) => (c / 2, Some(c), false),
                Guest(c) => (c / 2, Some(c), true),
            };
            let spec = JobSpec {
                name: name.into(),
                partition: if spare { "sweep" } else { "main" }.into(),
                command: format!("python -m tasks.{} --seed 17", name.replace('-', "_")),
                working_dir: format!("/work/{user}/experiments"),
                env: [("OMP_NUM_THREADS".into(), cpus.to_string())].into(),
                nodes: 1,
                cpus,
                gpus: u32::from(card.is_some()),
                gpu_type: card.map(|c| cluster.cards[c].model.clone()),
                memory_gb,
                time_limit_secs: limit * 60,
                priority: if spare { 100 } else { 900 - i as u32 * 7 },
                spare,
                checkpoint_cmd: spare.then(|| "python -m tasks.save".into()),
            };
            let end = cluster.now - if state.is_active() { 0 } else { 40 * i as i64 };
            let start = end - elapsed * 60 - (i as i64 * 17 % 60);
            let mut job = new_job(cluster.jobs.len(), spec, user, start - 55);
            if state == Pending {
                note(
                    &mut job,
                    start - 23,
                    "reservation",
                    "Waiting for an H100 in main",
                );
            } else {
                start_job(&mut job, start, vec![NODES[node].into()]);
                job.record.elapsed_secs = (end - start) as u64;
                note(&mut job, start + 10, "progress", "First batch processed");
                progress(&mut job);
                if state != Running {
                    let reason = match state {
                        Reclaimed => "The owner requested its GPU memory back.",
                        Preempted => "A higher-priority reservation needed the card.",
                        Failed => "The build exited with code 1 after a missing header.",
                        Cancelled => "Cancelled by the submitter.",
                        _ => "All work finished with exit code 0.",
                    };
                    finish(&mut job, end, state, reason);
                } else if let Some(c) = card {
                    cluster.assign(c, &job.record.id, spare);
                }
            }
            cluster.jobs.push(job);
        }
        cluster.cards[7].idle_secs = 427;
        cluster.utilization(0);
        cluster
    }

    fn index(&self, id: &str) -> Result<usize> {
        self.jobs
            .iter()
            .position(|j| j.record.id == id)
            .with_context(|| format!("Unknown job {id}"))
    }

    fn submit(&mut self, spec: JobSpec) -> Result<JobRecord> {
        spec.validate()?;
        let job = new_job(self.jobs.len(), spec, "you", self.now);
        let record = job.record.clone();
        self.jobs.push(job);
        self.publish(self.jobs.len() - 1);
        Ok(record)
    }

    fn publish(&self, index: usize) {
        if let Some(event) = self.jobs[index].events.last() {
            // A simulation can run without an event subscriber.
            drop(self.events.send(event.clone()));
        }
    }

    fn restore(&mut self, i: usize, cancelled: bool) -> JobRecord {
        let job = &mut self.jobs[i];
        let record = &mut job.record;
        record.state = JobState::Pending;
        record.started_at = None;
        record.elapsed_secs = 0;
        record.nodes.clear();
        record.gpu_role = None;
        record.reclaim_reason = None;
        job.log_tail.clear();
        let (kind, reason) = if cancelled {
            (
                "restored",
                "Cancellation undone. Original priority and queue age restored.",
            )
        } else {
            (
                "requeued",
                "Returned to the spare queue after yielding the GPU.",
            )
        };
        note(job, self.now, kind, reason);
        self.publish(i);
        self.jobs[i].record.clone()
    }

    fn assign(&mut self, card: usize, id: &str, guest: bool) {
        if guest {
            self.cards[card].guest_job = Some(id.into());
        } else {
            self.cards[card].owner_job = Some(id.into());
        }
    }

    fn release(&mut self, id: &str) {
        let mut displaced = Vec::new();
        for card in &mut self.cards {
            if card.owner_job.as_deref() == Some(id) {
                card.owner_job = None;
                if let Some(guest) = card.guest_job.take() {
                    displaced.push(guest);
                }
            }
            if card.guest_job.as_deref() == Some(id) {
                card.guest_job = None;
            }
        }
        // A multi-card guest must give up its other cards too.
        displaced.sort_unstable();
        displaced.dedup();
        for guest in displaced {
            for card in &mut self.cards {
                if card.guest_job.as_ref() == Some(&guest) {
                    card.guest_job = None;
                }
            }
            if let Ok(index) = self.index(&guest) {
                self.restore(index, false);
            }
        }
    }

    fn utilization(&mut self, delta: u64) {
        for (i, card) in self.cards.iter_mut().enumerate() {
            let phase = self.tick as f32 / 6.0 + i as f32 * 3.0;
            let guest = card.guest_job.is_some();
            card.owner_util_pct = match (&card.owner_job, guest) {
                (None, _) => 0.0,
                (_, true) => 18.0 + 11.0 * phase.sin(),
                (_, false) => 75.0 + 22.0 * phase.cos(),
            };
            card.guest_util_pct = if guest {
                88.0 - card.owner_util_pct + 8.0 * phase.cos()
            } else {
                0.0
            };
            if card.owner_job.is_none() && !guest {
                card.idle_secs += delta;
            } else {
                card.idle_secs = 0;
            }
        }
        for job in &mut self.jobs {
            let record = &mut job.record;
            if record.state == JobState::Running && record.gpus > 0 && !job.spec.spare {
                let lends = self.cards.iter().any(|card| {
                    card.owner_job.as_ref() == Some(&record.id) && card.guest_job.is_some()
                });
                record.gpu_role = Some(if lends {
                    GpuRole::OwnerLending
                } else {
                    GpuRole::Dedicated
                });
            }
        }
    }

    // The mock distributes the CPU and RAM request evenly over selected nodes.
    fn placement(&self, spec: &JobSpec, released: &[&str]) -> Option<(Vec<String>, Vec<usize>)> {
        let occupied =
            |id: &Option<String>| id.as_deref().is_some_and(|id| !released.contains(&id));
        let mut candidates = Vec::new();
        for node in NODES {
            let mut cpus = CPUS_PER_NODE;
            let mut memory = 512_u32;
            for job in &self.jobs {
                if job.record.state == JobState::Running
                    && !released.contains(&job.record.id.as_str())
                    && job.record.nodes.iter().any(|n| n == node)
                {
                    cpus = cpus.saturating_sub(job.spec.cpus.div_ceil(job.spec.nodes));
                    memory = memory.saturating_sub(job.spec.memory_gb.div_ceil(job.spec.nodes));
                }
            }
            if cpus < spec.cpus.div_ceil(spec.nodes) || memory < spec.memory_gb.div_ceil(spec.nodes)
            {
                continue;
            }
            let cards: Vec<_> = self
                .cards
                .iter()
                .enumerate()
                .filter_map(|(i, card)| {
                    let model = spec
                        .gpu_type
                        .as_ref()
                        .is_none_or(|ty| ty.eq_ignore_ascii_case(&card.model));
                    let free = if spec.spare {
                        card.lend_enabled && occupied(&card.owner_job) && !occupied(&card.guest_job)
                    } else {
                        !occupied(&card.owner_job)
                    };
                    (card.node == node && model && free).then_some(i)
                })
                .collect();
            candidates.push((node, cards));
        }
        candidates.sort_by_key(|(_, cards)| Reverse(cards.len()));
        candidates.truncate(spec.nodes as usize);
        let nodes: Vec<_> = candidates.iter().map(|(node, _)| (*node).into()).collect();
        let cards: Vec<_> = candidates
            .into_iter()
            .flat_map(|(_, cards)| cards)
            .take(spec.gpus as usize)
            .collect();
        (nodes.len() == spec.nodes as usize && cards.len() == spec.gpus as usize)
            .then_some((nodes, cards))
    }

    // Reuse the same placement checks when forecasting. Never give an ETA
    // for a job that still cannot fit after all current allocations finish.
    fn predicted_release(&self, spec: &JobSpec) -> Option<&JobRecord> {
        let mut running: Vec<_> = self
            .jobs
            .iter()
            .map(|j| &j.record)
            .filter(|r| r.state == JobState::Running)
            .collect();
        running.sort_by_key(|r| r.time_limit_secs.saturating_sub(r.elapsed_secs));
        let mut released = Vec::new();
        running.into_iter().find(|&r| {
            released.push(r.id.as_str());
            self.placement(spec, &released).is_some()
        })
    }

    fn advance(&mut self) {
        let tick = self.start.elapsed().as_secs();
        if tick == self.tick {
            return;
        }
        let delta = tick - self.tick;
        let reclaim = tick / 45 != self.tick / 45;
        self.tick = tick;
        self.now += delta as i64;
        if let Some((i, ready)) = self.requeue
            && tick >= ready
        {
            self.restore(i, false);
            self.requeue = None;
        }
        let mut pending = Vec::new();
        for i in 0..self.jobs.len() {
            let job = &mut self.jobs[i];
            match job.record.state {
                JobState::Running => {
                    let before = job.record.elapsed_secs;
                    job.record.elapsed_secs = (before + delta).min(job.record.time_limit_secs);
                    if job.record.elapsed_secs == job.record.time_limit_secs {
                        finish(
                            job,
                            self.now,
                            JobState::Completed,
                            "All work finished with exit code 0.",
                        );
                        let id = job.record.id.clone();
                        self.release(&id);
                        self.publish(i);
                    } else if before / 3 != job.record.elapsed_secs / 3 {
                        progress(job);
                    }
                }
                JobState::Pending
                    if job
                        .events
                        .last()
                        .is_some_and(|e| self.now - e.timestamp >= 3) =>
                {
                    pending.push((Reverse(job.record.priority), i));
                }
                JobState::Pending
                | JobState::Preempted
                | JobState::Reclaimed
                | JobState::Completed
                | JobState::Failed
                | JobState::Cancelled => {}
            }
        }
        if reclaim
            && let Some(i) = self.jobs.iter().position(|j| {
                j.record.state == JobState::Running
                    && j.spec.spare
                    && j.spec.gpus > 0
                    && self.cards.iter().any(|c| {
                        c.guest_job.as_ref() == Some(&j.record.id) && c.owner_job.is_some()
                    })
            })
        {
            let job = &mut self.jobs[i];
            if tick / 45 % 2 == 1 {
                finish(
                    job,
                    self.now,
                    JobState::Reclaimed,
                    "The owner requested its GPU memory back.",
                );
            } else {
                finish(
                    job,
                    self.now,
                    JobState::Preempted,
                    "A higher-priority reservation needed the card.",
                );
            }
            let id = job.record.id.clone();
            self.release(&id);
            self.requeue = Some((i, tick + 12));
            self.publish(i);
        }
        pending.sort_unstable();
        for (_, i) in pending {
            if let Some((nodes, cards)) = self.placement(&self.jobs[i].spec, &[]) {
                let id = self.jobs[i].record.id.clone();
                for card in cards {
                    self.assign(card, &id, self.jobs[i].spec.spare);
                }
                start_job(&mut self.jobs[i], self.now, nodes);
                self.publish(i);
            }
        }
        self.utilization(delta);
        if tick / 5 != (tick - delta) / 5
            && let Some(job) = self
                .jobs
                .iter()
                .find(|j| j.record.state == JobState::Running)
        {
            drop(self.events.send(JobEvent {
                timestamp: self.now,
                job_id: job.record.id.clone(),
                kind: "progress".into(),
                message: format!("{} seconds elapsed", job.record.elapsed_secs),
            }));
        }
    }

    fn explain(&self, job: &mut JobDetail) {
        let record = &job.record;
        let suggestions = &mut job.why_suggestions;
        let summary = match record.state {
            JobState::Pending if self.placement(&job.spec, &[]).is_some() => {
                "Resources are available. The job can start on the next scheduling pass.".into()
            }
            JobState::Pending => {
                if record.time_limit_secs > 900 {
                    suggestions.push("Try a 15-minute limit to fit a shorter backfill window.".into());
                }
                if record.gpu_type.is_some() {
                    suggestions.push("Leave GPU type blank to accept any available model.".into());
                }
                if let Some(r) = self.predicted_release(&job.spec) {
                    let wait = r.time_limit_secs.saturating_sub(r.elapsed_secs);
                    let eta = i64::try_from(wait).ok().and_then(|s| self.now.checked_add(s))
                        .and_then(|s| DateTime::<Utc>::from_timestamp(s, 0))
                        .map_or_else(|| "after release".into(), |t| t.format("%H:%M UTC").to_string());
                    format!("Waiting for resources in {}. Estimated start around {eta} when #{} ({}) releases its allocation, subject to queue priority.", record.partition, r.id, r.name)
                } else {
                    suggestions.push("Check node count and resource sizes against the available nodes.".into());
                    "No matching allocation is available. The start time is unknown.".into()
                }
            }
            JobState::Running => match record.gpu_role {
                Some(GpuRole::SpareGuest) => "Using spare GPU capacity. This job can be interrupted when the owner needs it.".into(),
                Some(GpuRole::OwnerLending) => "Running with priority access. A guest is using this allocation's spare GPU capacity.".into(),
                Some(GpuRole::Dedicated) | None => format!("The requested resources were available on {}.", record.nodes.join(", ")),
            },
            JobState::Preempted | JobState::Reclaimed | JobState::Completed | JobState::Failed | JobState::Cancelled => {
                if record.state == JobState::Failed {
                    suggestions.push("Check the build dependencies in the working directory before rerunning.".into());
                } else if record.reclaim_reason.is_some() {
                    suggestions.push("Save a checkpoint regularly or resubmit to main for dedicated access.".into());
                }
                job.events.last().map(|e| e.message.clone()).unwrap_or_default()
            }
        };
        job.why_summary = Some(summary);
    }
}

fn new_job(index: usize, spec: JobSpec, user: &str, submitted_at: i64) -> JobDetail {
    let mut job = JobDetail {
        record: JobRecord {
            id: (FIRST_ID + index).to_string(),
            name: spec.name.clone(),
            user: user.into(),
            partition: spec.partition.clone(),
            state: JobState::Pending,
            priority: spec.priority,
            nodes: Vec::new(),
            cpus: spec.cpus,
            gpus: spec.gpus,
            gpu_type: spec.gpu_type.clone(),
            gpu_role: None,
            memory_gb: spec.memory_gb,
            elapsed_secs: 0,
            time_limit_secs: spec.time_limit_secs,
            reclaim_reason: None,
            submitted_at,
            started_at: None,
        },
        spec,
        why_summary: None,
        why_suggestions: Vec::new(),
        events: Vec::new(),
        log_tail: Vec::new(),
    };
    note(
        &mut job,
        submitted_at,
        "submitted",
        "Accepted into the queue",
    );
    job
}

fn note(job: &mut JobDetail, timestamp: i64, kind: &str, message: &str) {
    job.events.push(JobEvent {
        timestamp,
        job_id: job.record.id.clone(),
        kind: kind.into(),
        message: message.into(),
    });
    if job.events.len() > 128 {
        job.events.remove(1);
    }
}

fn start_job(job: &mut JobDetail, now: i64, nodes: Vec<String>) {
    job.record.state = JobState::Running;
    job.record.started_at = Some(now);
    job.record.gpu_role = (job.spec.gpus > 0).then_some(if job.spec.spare {
        GpuRole::SpareGuest
    } else {
        GpuRole::Dedicated
    });
    let message = format!("Allocated {} CPUs on {}", job.spec.cpus, nodes.join(", "));
    job.record.nodes = nodes;
    note(job, now, "started", &message);
    job.log_tail.push(message);
    job.log_tail.push(format!("$ {}", job.spec.command));
}

fn progress(job: &mut JobDetail) {
    let secs = job.record.elapsed_secs;
    let batch = secs / 3 + 1;
    job.log_tail.push(format!(
        "[{secs:>5}s] batch {batch:>5}   {} records processed",
        batch * 256
    ));
    if job.log_tail.len() > 120 {
        job.log_tail.remove(0);
    }
}

fn finish(job: &mut JobDetail, now: i64, state: JobState, reason: &str) {
    job.record.state = state;
    let kind = match state {
        JobState::Reclaimed => "gpu_reclaimed",
        JobState::Preempted => "preempting",
        JobState::Running
        | JobState::Pending
        | JobState::Completed
        | JobState::Failed
        | JobState::Cancelled => "finished",
    };
    if matches!(state, JobState::Reclaimed | JobState::Preempted) {
        job.record.reclaim_reason = Some(reason.into());
    }
    job.log_tail.push(reason.into());
    note(job, now, kind, reason);
}

#[async_trait]
impl PurrClient for MockPurrClient {
    async fn list_jobs(&self, filter: JobFilter) -> Result<Vec<JobRecord>> {
        Ok(self
            .cluster()?
            .jobs
            .iter()
            .rev()
            .filter(|j| filter.matches(&j.record))
            .map(|j| j.record.clone())
            .collect())
    }

    async fn get_job(&self, job_id: &str) -> Result<JobDetail> {
        let cluster = self.cluster()?;
        let mut job = cluster.jobs[cluster.index(job_id)?].clone();
        cluster.explain(&mut job);
        Ok(job)
    }

    async fn list_gpus(&self) -> Result<Vec<GpuSlot>> {
        Ok(self.cluster()?.cards.clone())
    }

    async fn total_cpus(&self) -> Result<Option<u32>> {
        Ok(Some(CPUS_PER_NODE * NODES.len() as u32))
    }

    async fn submit_job(&self, spec: JobSpec) -> Result<JobRecord> {
        self.cluster()?.submit(spec)
    }

    async fn rerun_job(&self, job_id: &str) -> Result<JobRecord> {
        let mut cluster = self.cluster()?;
        let spec = cluster.jobs[cluster.index(job_id)?].spec.clone();
        cluster.submit(spec)
    }

    async fn cancel_job(&self, job_id: &str) -> Result<()> {
        let mut cluster = self.cluster()?;
        let index = cluster.index(job_id)?;
        let now = cluster.now;
        let job = &mut cluster.jobs[index];
        ensure!(
            job.record.state.is_active(),
            "Job {job_id} is no longer active"
        );
        finish(job, now, JobState::Cancelled, "Cancelled by the submitter.");
        cluster.release(job_id);
        cluster.utilization(0);
        cluster.cancelled = Some(index);
        cluster.publish(index);
        Ok(())
    }

    async fn undo_last_cancel(&self) -> Result<Option<JobRecord>> {
        let mut cluster = self.cluster()?;
        Ok(cluster.cancelled.take().map(|i| cluster.restore(i, true)))
    }

    async fn stream_events(&self) -> Result<EventStream> {
        let mut receiver = self.cluster()?.events.subscribe();
        let client = self.clone();
        Ok(Box::pin(async_stream::try_stream! {
            let mut timer = tokio::time::interval(Duration::from_secs(1));
            timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                let event = tokio::select! {
                    _ = timer.tick() => None,
                    event = receiver.recv() => Some(event),
                };
                if let Some(event) = event {
                    yield event?;
                } else {
                    client.cluster().map(drop)?;
                }
            }
        }))
    }
}
