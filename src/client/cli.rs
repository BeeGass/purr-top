//! Subprocess adapter for the native purr commands. Only read-only queries
//! may fall back to another representation. Never retry a mutation.

mod logs;
mod records;
#[cfg(test)]
mod tests;

use std::{
    collections::{BTreeMap, HashSet, VecDeque},
    path::PathBuf,
    process::Stdio,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use async_trait::async_trait;
use serde_json::Value;
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, BufReader},
    process::Command,
    sync::Mutex,
    time::timeout,
};

use super::{DetailScope, EventStream, PurrClient};
use crate::model::{GpuSlot, JobDetail, JobFilter, JobRecord, JobSpec, JobState, Status};
use logs::Follower;
pub use records::parse_event;
pub(crate) use records::{parse_record, spec_from_record};

const MAX_EVENT_LINE_BYTES: usize = 1024 * 1024;

/// Scheduler client backed by commands from one configured purr executable.
pub struct CliPurrClient {
    binary: PathBuf,
    wsl: bool,
    cancelled: Mutex<Option<String>>,
    follower: Mutex<Option<Follower>>,
    position: Arc<AtomicU64>,
    invocations: Mutex<VecDeque<Invocation>>,
}

// Both submit_line and command in purr's JSON join argv with spaces. Keep
// the original quoting and environment only for recent local submissions.
struct Invocation {
    id: String,
    submitted_at: i64,
    command: String,
    env: BTreeMap<String, String>,
}

impl CliPurrClient {
    /// Select a native executable by path or by name on `PATH`.
    #[must_use]
    pub fn new(binary: impl Into<PathBuf>) -> Self {
        Self {
            binary: binary.into(),
            wsl: false,
            cancelled: Mutex::new(None),
            follower: Mutex::new(None),
            position: Arc::default(),
            invocations: Mutex::new(VecDeque::new()),
        }
    }

    /// Select the executable as seen from the default WSL distribution.
    #[must_use]
    pub fn wsl(binary: impl Into<PathBuf>) -> Self {
        Self {
            wsl: true,
            ..Self::new(binary)
        }
    }

    fn command(&self, directory: &str) -> Result<Command> {
        let mut cmd = if self.wsl {
            let mut cmd = Command::new("wsl.exe");
            if !directory.is_empty() {
                let binary = self.binary.to_string_lossy();
                ensure!(
                    !binary.contains('/') || binary.starts_with('/'),
                    "Use an absolute Linux path for PURR_BIN with a WSL job directory."
                );
                cmd.args(["--cd", directory]);
            }
            cmd.arg("--exec").arg(&self.binary);
            cmd
        } else {
            // A relative PURR_BIN such as ./bin/purr refers to the GUI's
            // launch directory even when the job runs somewhere else.
            let mut cmd = if !directory.is_empty()
                && self.binary.is_relative()
                && self.binary.components().count() > 1
            {
                Command::new(std::path::absolute(&self.binary)?)
            } else {
                Command::new(&self.binary)
            };
            if !directory.is_empty() {
                cmd.current_dir(directory);
            }
            cmd
        };
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        cmd.stdin(Stdio::null()).kill_on_drop(true);
        Ok(cmd)
    }

    async fn run(&self, args: &[&str]) -> Result<String> {
        let mut cmd = self.command("")?;
        if matches!(args[0], "why" | "status") {
            // These two read operations need the human explanation and full
            // status document. Keep the original authentication and scope.
            cmd.env_remove("PURR_AGENT");
        }
        execute(cmd.args(args), args[0]).await
    }

    async fn queue(&self) -> Result<Vec<Value>> {
        let response = self.run(&["queue", "--json"]).await?;
        if let Ok(rows) = records::rows(&response, "jobs")
            && rows
                .iter()
                .all(|v| v["array_task_string"].as_str().is_none_or(str::is_empty))
        {
            return Ok(rows);
        }
        // A folded pending row names an entire array. Expand it before
        // presenting actions so a single row cannot cancel unrelated tasks.
        records::rows(&self.run(&["squeue", "--array", "--json"]).await?, "jobs")
    }

    async fn history(&self) -> Result<Vec<Value>> {
        let response = self.run(&["history", "--json", "-n", "100"]).await?;
        records::rows(&response, "jobs")
    }

    async fn status(&self, id: &str) -> Result<(JobRecord, Value)> {
        let response = self.run(&["status", id]).await?;
        let row = records::rows(&response, "jobs")?
            .into_iter()
            .find(|v| records::job_id(v).as_deref() == Some(id))
            .with_context(|| format!("Job {id} missing from purr status"))?;
        Ok((parse_record(&row)?, row))
    }

    async fn recovered_spec(&self, raw: &Value, record: &JobRecord) -> JobSpec {
        let mut spec = spec_from_record(raw, record);
        if let Some(original) = self
            .invocations
            .lock()
            .await
            .iter()
            .find(|entry| entry.id == record.id && entry.submitted_at == record.submitted_at)
        {
            spec.command.clone_from(&original.command);
            spec.env.clone_from(&original.env);
        }
        spec
    }

    async fn read_detail(&self, id: &str, scope: Option<DetailScope>) -> Result<JobDetail> {
        check_id(id)?;
        let (mut record, raw) = self.status(id).await?;
        let spec = self.recovered_spec(&raw, &record).await;
        let wants = |section| scope.is_none_or(|selected| selected == section);
        let classify =
            record.state == JobState::Failed && records::state_name(&raw) == Some("TIMEOUT");

        let overview = async {
            if !wants(DetailScope::Overview) {
                return (None, Vec::new());
            }
            let explanation = self
                .run(&["why", id])
                .await
                .unwrap_or_else(|error| format!("Explanation unavailable. {error}"));
            records::explanation(&explanation)
        };
        let timeline = async {
            // Older controllers report GPU idle reclamation as TIMEOUT.
            // Its event reason is necessary for the common state field.
            if wants(DetailScope::Timeline) || classify {
                self.run(&["events", "-j", id]).await.unwrap_or_default()
            } else {
                String::new()
            }
        };
        let logs = async {
            if !wants(DetailScope::Logs) {
                return Vec::new();
            }
            self.tail(id, record.state.is_active())
                .await
                .unwrap_or_else(|error| vec![format!("Logs unavailable. {error}")])
        };
        let ((why_summary, why_suggestions), event_lines, log_tail) =
            tokio::join!(overview, timeline, logs);
        if classify {
            records::classify_timeouts(std::slice::from_mut(&mut record), &event_lines);
        }
        let mut events = Vec::new();
        if wants(DetailScope::Timeline) {
            events.extend(
                event_lines
                    .lines()
                    .rev()
                    .filter_map(|line| parse_event(line).ok())
                    .filter(|event| event.job_id == id)
                    .take(128),
            );
            events.reverse();
        }
        Ok(JobDetail {
            spec,
            record,
            why_summary,
            why_suggestions,
            events,
            log_tail,
        })
    }

    async fn accepted(&self, id: &str) -> Result<JobRecord> {
        self.status(id)
            .await
            .map(|(record, _)| record)
            .with_context(|| {
                format!(
                    "Purr accepted job {id}, but status is unavailable. Refresh before retrying."
                )
            })
    }

    async fn tail(&self, id: &str, active: bool) -> Result<Vec<String>> {
        let mut current = self.follower.lock().await;
        if current
            .as_ref()
            .is_none_or(|log| log.needs_restart(id, active))
        {
            let mut cmd = self.command("")?;
            cmd.args(["logs", "-f", id]);
            *current = Some(Follower::start(id, cmd)?);
        }
        Ok(current
            .as_ref()
            .context("Log follower unavailable")?
            .snapshot()
            .await)
    }
}

async fn execute(cmd: &mut Command, action: &str) -> Result<String> {
    let output = timeout(Duration::from_secs(10), cmd.output())
        .await
        .with_context(|| format!("purr {action} timed out. Refresh before retrying."))?
        .with_context(|| format!("Cannot run purr {action}"))?;
    let error = String::from_utf8_lossy(&output.stderr);
    let text = String::from_utf8_lossy(&output.stdout);
    if !output.status.success() || (action == "cancel" && error.contains("over already")) {
        let diagnostic = if error.is_empty() { &text } else { &error };
        let message: String = diagnostic.trim().chars().take(400).collect();
        bail!("purr {action} ({}) {message}", output.status);
    }
    Ok(text.into_owned())
}

pub(crate) fn check_id(id: &str) -> Result<()> {
    let digits = |s: &str| s.bytes().all(|c| c.is_ascii_digit()) && s.parse::<u32>().is_ok();
    let (job, task) = id.split_once('_').map_or((id, None), |(a, b)| (a, Some(b)));
    ensure!(
        digits(job) && !job.starts_with('0') && task.is_none_or(digits),
        "Expected a numeric purr job ID or array task"
    );
    Ok(())
}

fn submission_id(output: &str) -> Result<String> {
    for line in output.lines().map(str::trim) {
        if let Ok(v) = serde_json::from_str::<Value>(line)
            && let Some(id) = records::job_id(&v)
        {
            check_id(&id)?;
            return Ok(id);
        }
        let bare = line.strip_prefix("Submitted batch job ").unwrap_or(line);
        let id = bare.split(';').next().unwrap_or_default();
        if check_id(id).is_ok() {
            return Ok(id.to_owned());
        }
    }
    bail!("Purr returned no job ID. Check the queue before resubmitting.")
}

async fn read_event_line(
    input: &mut (impl AsyncBufRead + Unpin),
    line: &mut Vec<u8>,
) -> Result<bool> {
    line.clear();
    input
        .take((MAX_EVENT_LINE_BYTES + 1) as u64)
        .read_until(b'\n', line)
        .await?;
    ensure!(line.len() <= MAX_EVENT_LINE_BYTES, "Oversized purr event");
    Ok(!line.is_empty())
}

/// A display-only representation of the exact argument list, with the job's
/// environment values omitted. Execution always uses Command::args directly.
///
/// # Errors
///
/// Returns an error if the job draft uses an option unsupported by `purr batch`.
pub fn batch_preview(spec: &JobSpec) -> Result<String> {
    Ok(format!(
        "purr {}",
        shell_words::join(batch_args(spec, true)?)
    ))
}

fn batch_args(spec: &JobSpec, redact_env: bool) -> Result<Vec<String>> {
    let words = spec.validated_argv()?;
    ensure!(
        spec.nodes == 1,
        "purr batch accepts one node. Use sbatch for multi-node allocations."
    );
    ensure!(
        spec.priority == 0,
        "purr batch assigns priority automatically. Set priority to 0."
    );
    ensure!(
        spec.checkpoint_cmd.is_none(),
        "purr batch does not accept a checkpoint command. Handle checkpoints in your program."
    );
    // The Slurm duration grammar rounds up to whole minutes, reserving the
    // two largest 32-bit minute values as sentinels.
    ensure!(
        spec.time_limit_secs.div_ceil(60) <= 0xffff_fffd,
        "Time limit exceeds purr's maximum of 4,294,967,293 minutes."
    );
    if let Some(model) = &spec.gpu_type {
        ensure!(
            model
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c)),
            "Enter one GPU model using letters, numbers, underscores, hyphens or dots."
        );
    }
    let mut args = vec![
        "batch".to_owned(),
        format!("--name={}", spec.name),
        format!("--partition={}", spec.partition),
        format!("--cpus={}", spec.cpus),
        format!("--mem={}G", spec.memory_gb),
        format!("--time={}s", spec.time_limit_secs),
    ];
    if spec
        .gpu_type
        .as_deref()
        .is_some_and(|s| s.eq_ignore_ascii_case("shard"))
    {
        args.push(format!("--shards={}", spec.gpus));
    } else if spec.gpus > 0 {
        let model = spec
            .gpu_type
            .as_ref()
            .map(|s| format!("{s}:"))
            .unwrap_or_default();
        args.push(format!("--gpus={model}{}", spec.gpus));
    }
    args.push("--".into());
    if !spec.env.is_empty() {
        // Keep job variables out of the scheduler client's own environment.
        args.extend(["/usr/bin/env".into(), "--".into()]);
        args.extend(spec.env.iter().map(|(key, value)| {
            let value = if redact_env { "•••" } else { value };
            format!("{key}={value}")
        }));
    }
    args.extend(words);
    Ok(args)
}

#[async_trait]
impl PurrClient for CliPurrClient {
    async fn list_jobs(&self, filter: JobFilter) -> Result<Vec<JobRecord>> {
        let live_only = !filter.states.is_empty()
            && filter
                .states
                .iter()
                .all(|state| matches!(state, Status::Running | Status::Guest | Status::Pending));
        let history = async {
            if live_only {
                Ok(vec![])
            } else {
                self.history().await
            }
        };
        let (queue, history) = tokio::join!(self.queue(), history);
        let mut seen = HashSet::new();
        let mut jobs = Vec::new();
        let mut timeouts = Vec::new();
        // The live record wins when a job appears in both snapshots.
        for row in queue?.into_iter().chain(history?) {
            let job = parse_record(&row)?;
            if !seen.insert(job.id.clone()) {
                continue;
            }
            if job.state == JobState::Failed && records::state_name(&row) == Some("TIMEOUT") {
                timeouts.push(job.id.clone());
            }
            jobs.push(job);
        }
        if !live_only
            && !timeouts.is_empty()
            && let Ok(events) = self.run(&["events", "-j", &timeouts.join(",")]).await
        {
            records::classify_timeouts(&mut jobs, &events);
        }
        jobs.retain(|job| filter.matches(job));
        Ok(jobs)
    }

    async fn get_job(&self, job_id: &str) -> Result<JobDetail> {
        self.read_detail(job_id, None).await
    }

    async fn get_section(&self, job_id: &str, scope: DetailScope) -> Result<JobDetail> {
        self.read_detail(job_id, Some(scope)).await
    }

    async fn get_spec(&self, job_id: &str) -> Result<JobSpec> {
        check_id(job_id)?;
        let (record, raw) = self.status(job_id).await?;
        Ok(self.recovered_spec(&raw, &record).await)
    }

    async fn list_gpus(&self) -> Result<Vec<GpuSlot>> {
        let response = self.run(&["gpus", "--json"]).await?;
        records::rows(&response, "gpus")?
            .iter()
            .map(records::gpu)
            .collect()
    }

    async fn total_cpus(&self) -> Result<Option<u32>> {
        let response = self.run(&["scontrol", "--json", "show", "nodes"]).await?;
        let mut total = 0u64;
        for node in records::rows(&response, "nodes")? {
            let n = node["effective_cpus"]
                .as_u64()
                .or_else(|| node["cpus"].as_u64())
                .context("Missing CPU count")?;
            total = total.checked_add(n).context("Invalid CPU count")?;
        }
        Ok(Some(u32::try_from(total)?))
    }

    async fn submit_job(&self, spec: JobSpec) -> Result<JobRecord> {
        let mut cmd = self.command(&spec.working_dir)?;
        // purr batch reads sbatch environment defaults before its command
        // line. Keep account and policy settings, but do not turn one request
        // into an array, a blocking wait, a different target or extra GPUs.
        for key in [
            "SBATCH_ARRAY_INX",
            "SBATCH_WAIT",
            "SBATCH_CLUSTERS",
            "SBATCH_GPUS",
            "SBATCH_GPUS_PER_NODE",
            "SBATCH_GPUS_PER_SOCKET",
            "SBATCH_GPUS_PER_TASK",
            "SBATCH_GRES",
        ] {
            cmd.env_remove(key);
        }
        cmd.args(batch_args(&spec, false)?);
        let output = execute(&mut cmd, "batch").await?;
        let record = self.accepted(&submission_id(&output)?).await?;
        if record.submitted_at > 0 {
            let mut invocations = self.invocations.lock().await;
            invocations.push_front(Invocation {
                id: record.id.clone(),
                submitted_at: record.submitted_at,
                command: spec.command,
                env: spec.env,
            });
            invocations.truncate(32);
        }
        Ok(record)
    }

    async fn cancel_job(&self, job_id: &str) -> Result<()> {
        check_id(job_id)?;
        let mut last = self.cancelled.lock().await;
        self.run(&["cancel", job_id]).await?;
        *last = Some(job_id.to_owned());
        Ok(())
    }

    async fn undo_last_cancel(&self) -> Result<Option<JobRecord>> {
        let mut last = self.cancelled.lock().await;
        let Some(id) = last.as_deref() else {
            return Ok(None);
        };
        // Other clients can cancel jobs between the toast and the click.
        self.run(&["undo", "--json", id]).await?;
        let id = last.take().context("Missing cancelled job")?;
        drop(last);
        self.accepted(&id).await.map(Some)
    }

    async fn rerun_job(&self, job_id: &str) -> Result<JobRecord> {
        check_id(job_id)?;
        let output = self.run(&["rerun", job_id]).await?;
        self.accepted(&submission_id(&output)?).await
    }

    async fn stream_events(&self) -> Result<EventStream> {
        let position = self.position.clone();
        let mut cmd = self.command("")?;
        cmd.args(["events", "--follow"]);
        let cursor = position.load(Ordering::Relaxed);
        if cursor > 0 {
            cmd.arg(format!("--since={cursor}"));
        }
        let mut child = cmd.stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
        let mut input = BufReader::new(child.stdout.take().context("No purr events pipe")?);
        Ok(Box::pin(async_stream::try_stream! {
            let mut line = Vec::new();
            while read_event_line(&mut input, &mut line).await? {
                let line = std::str::from_utf8(&line)?;
                if line.trim().is_empty() {
                    continue;
                }
                let value: Value = serde_json::from_str(line)?;
                let event = records::event(&value)?;
                if let Some(seq) = value["position"].as_u64().or_else(|| value["to"].as_u64()) {
                    position.store(seq, Ordering::Relaxed);
                }
                yield event;
            }
            let status = child.wait().await?;
            if !status.success() {
                Err(anyhow::anyhow!("purr events ended ({status})"))?;
            }
        }))
    }
}
