//! Scheduler values use Unix timestamps and durations in whole seconds.
// GUARDRAIL-ALLOW(DESIGN-PARSE-DONT-VALIDATE): owner=client reason=The command, environment, duration and filter have distinct input grammars.
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};

/// Application-level scheduler state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum JobState {
    /// Waiting for scheduling.
    Pending,
    /// Holding an allocation and running.
    Running,
    /// Interrupted by the scheduler.
    Preempted,
    /// Interrupted to free lent capacity.
    Reclaimed,
    /// Finished successfully.
    Completed,
    /// Finished with an error or exceeded a limit.
    Failed,
    /// Stopped by a cancellation request.
    Cancelled,
}

impl JobState {
    /// Whether the job is running or waiting for an allocation.
    #[must_use]
    pub fn is_active(self) -> bool {
        matches!(self, Self::Running | Self::Pending)
    }
}

/// GPU placement relative to other jobs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GpuRole {
    /// Owns the allocated capacity.
    Dedicated,
    /// Owns capacity that another job can borrow.
    OwnerLending,
    /// Borrows capacity from a separate job.
    SpareGuest,
}

/// Queue fields shared by the desktop and bar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobRecord {
    /// Scheduler ID, including the array task suffix when present.
    pub id: String,
    /// Scheduler display name.
    pub name: String,
    /// Submitting user.
    pub user: String,
    /// Target partition.
    pub partition: String,
    /// Current scheduler state.
    pub state: JobState,
    /// Priority reported by the scheduler.
    pub priority: u32,
    /// Allocated node names or controller-provided host ranges.
    pub nodes: Vec<String>,
    /// CPU count.
    pub cpus: u32,
    /// Physical GPU count.
    pub gpus: u32,
    /// Requested GPU model when provided.
    pub gpu_type: Option<String>,
    /// GPU ownership or borrowing role when known.
    pub gpu_role: Option<GpuRole>,
    /// Memory request expressed in GiB.
    pub memory_gb: u32,
    /// Runtime so far in seconds.
    pub elapsed_secs: u64,
    /// Requested runtime in seconds. Zero means the limit was unavailable.
    pub time_limit_secs: u64,
    /// Scheduler explanation for preemption or reclamation.
    pub reclaim_reason: Option<String>,
    /// Unix timestamp for submission. Zero means unknown.
    pub submitted_at: i64,
    /// Unix timestamp for an actual start.
    pub started_at: Option<i64>,
}

/// Placement and utilization reported for one physical GPU.
// GUARDRAIL-ALLOW(DESIGN-BOOL-STATE-MATRIX): owner=client reason=Both sensor availability flags are independent of the lending policy.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GpuSlot {
    /// Host reporting the device.
    pub node: String,
    /// Device index on the host.
    pub index: u32,
    /// GPU model name.
    pub model: String,
    /// Job that owns the device.
    pub owner_job: Option<String>,
    /// Job borrowing the device.
    pub guest_job: Option<String>,
    /// A missing or stale sample must not be displayed as zero utilization.
    #[serde(default)]
    pub measured: bool,
    /// Owner compute percentage when a sample is available.
    pub owner_util_pct: f32,
    /// Guest compute percentage when a sample is available.
    pub guest_util_pct: f32,
    /// The owner activity sample can be absent even on a measured card.
    #[serde(default)]
    pub idle_measured: bool,
    /// Seconds since the owner's last activity, when measured.
    pub idle_secs: u64,
    /// Whether the device can be lent.
    pub lend_enabled: bool,
}

/// Scheduler timeline event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobEvent {
    /// Unix timestamp, or zero for an untimed cursor gap.
    pub timestamp: i64,
    /// Scheduler job ID, or an empty string for cluster events.
    pub job_id: String,
    /// Scheduler event name.
    pub kind: String,
    /// Display text supplied by or derived from the event.
    pub message: String,
}

/// Inspector data. Serialization can contain private commands, settings and logs.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobDetail {
    /// Current queue or history record.
    pub record: JobRecord,
    /// Reconstructed job specification.
    pub spec: JobSpec,
    /// Scheduler explanation, when available.
    pub why_summary: Option<String>,
    /// Suggested changes from the scheduler.
    pub why_suggestions: Vec<String>,
    /// Recent events for this job.
    pub events: Vec<JobEvent>,
    /// Bounded recent log lines.
    pub log_tail: Vec<String>,
}

impl fmt::Debug for JobDetail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JobDetail")
            .field("id", &self.record.id)
            .field("state", &self.record.state)
            .field("has_why_summary", &self.why_summary.is_some())
            .field("suggestion_count", &self.why_suggestions.len())
            .field("event_count", &self.events.len())
            .field("log_line_count", &self.log_tail.len())
            .finish_non_exhaustive()
    }
}

/// Editable job draft or template. Serialization preserves the command and environment.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobSpec {
    /// Scheduler display name.
    pub name: String,
    /// Queue partition.
    pub partition: String,
    /// Shell-quoted arguments. The client executes the resulting argument vector directly.
    pub command: String,
    /// Working directory. Empty uses the client's default.
    pub working_dir: String,
    /// Variables supplied to the job, including any sensitive values.
    pub env: BTreeMap<String, String>,
    /// Requested node count.
    pub nodes: u32,
    /// Requested CPU count.
    pub cpus: u32,
    /// Requested GPU count, or shards when the GPU type is `shard`.
    pub gpus: u32,
    /// Optional GPU model or `shard`.
    pub gpu_type: Option<String>,
    /// Requested memory in GiB.
    pub memory_gb: u32,
    /// Requested runtime in seconds.
    pub time_limit_secs: u64,
    /// Requested priority. Zero selects the scheduler default.
    pub priority: u32,
    /// Whether this draft requests borrowed GPU capacity.
    pub spare: bool,
    /// Optional checkpoint command for backends that support it.
    pub checkpoint_cmd: Option<String>,
}

impl fmt::Debug for JobSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JobSpec")
            .field("name", &self.name)
            .field("partition", &self.partition)
            .field("nodes", &self.nodes)
            .field("cpus", &self.cpus)
            .field("gpus", &self.gpus)
            .field("gpu_type", &self.gpu_type)
            .field("memory_gb", &self.memory_gb)
            .field("time_limit_secs", &self.time_limit_secs)
            .field("priority", &self.priority)
            .field("spare", &self.spare)
            .finish_non_exhaustive()
    }
}

impl Default for JobSpec {
    fn default() -> Self {
        Self {
            name: String::new(),
            partition: "main".into(),
            command: String::new(),
            working_dir: String::new(),
            env: BTreeMap::new(),
            nodes: 1,
            cpus: 8,
            gpus: 0,
            gpu_type: None,
            memory_gb: 32,
            time_limit_secs: 3600,
            priority: 0,
            spare: false,
            checkpoint_cmd: None,
        }
    }
}

impl JobSpec {
    /// Check the general shape of a submission draft.
    ///
    /// # Errors
    ///
    /// Returns an error for malformed arguments or environment variables,
    /// unsupported character sequences or missing required resources.
    pub fn validate(&self) -> Result<()> {
        self.validated_argv().map(|_| ())
    }

    pub(crate) fn validated_argv(&self) -> Result<Vec<String>> {
        ensure!(!self.name.trim().is_empty(), "Enter a job name.");
        ensure!(!self.partition.trim().is_empty(), "Enter a partition.");
        ensure!(
            !self.name.contains('\0')
                && !self.partition.contains('\0')
                && !self.working_dir.contains('\0'),
            "Name, partition and directory must not contain NUL characters."
        );
        let argv = validate_command(&self.command, "Command")?;
        if let Some(cmd) = &self.checkpoint_cmd {
            validate_command(cmd, "Checkpoint command")?;
        }
        ensure!(self.nodes > 0, "Request at least one node.");
        ensure!(self.cpus > 0, "Request at least one CPU.");
        ensure!(self.memory_gb > 0, "Request at least 1 GB of memory.");
        ensure!(self.time_limit_secs > 0, "Enter a positive time limit.");
        ensure!(
            !self.spare || self.gpus > 0,
            "Request a GPU to run as a guest."
        );
        if let Some(model) = &self.gpu_type {
            ensure!(self.gpus > 0, "Request a GPU or clear the GPU type.");
            ensure!(
                !model.trim().is_empty() && !model.contains('\0'),
                "Enter a GPU type or leave it blank."
            );
        }
        for (key, value) in &self.env {
            validate_variable(key, value)?;
        }
        Ok(argv)
    }
}

fn validate_command(cmd: &str, field: &str) -> Result<Vec<String>> {
    ensure!(!cmd.contains('\0'), "{field} contains a NUL character.");
    let words =
        shell_words::split(cmd).with_context(|| format!("{field} has an unmatched quote."))?;
    ensure!(
        words.first().is_some_and(|s| !s.trim().is_empty()),
        "{field} needs an executable."
    );
    Ok(words)
}

fn validate_variable(key: &str, value: &str) -> Result<()> {
    let mut chars = key.chars();
    ensure!(
        chars
            .next()
            .is_some_and(|c| c == '_' || c.is_ascii_alphabetic())
            && chars.all(|c| c == '_' || c.is_ascii_alphanumeric()),
        "Use a variable name such as TASK_ID."
    );
    ensure!(
        !value.contains(['\0', '\r', '\n']),
        "Use one line per variable."
    );
    Ok(())
}

/// Parse an editable sequence of `KEY=VALUE` lines.
///
/// # Errors
///
/// Returns an error for missing assignments, invalid names or values, or
/// repeated variable names.
pub fn parse_env(input: &str) -> Result<BTreeMap<String, String>> {
    let mut env = BTreeMap::new();
    for (index, line) in input.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let line_no = index + 1;
        let (key, value) = line
            .split_once('=')
            .with_context(|| format!("Environment line {line_no} needs KEY=VALUE."))?;
        validate_variable(key, value)
            .with_context(|| format!("Invalid variable on environment line {line_no}."))?;
        ensure!(
            env.insert(key.to_owned(), value.to_owned()).is_none(),
            "Duplicate variable {key}."
        );
    }
    Ok(env)
}

/// Parse H:MM:SS or a sequence such as 1d2h30m. Bare numbers are ambiguous.
///
/// # Errors
///
/// Returns an error for invalid syntax, zero duration or arithmetic overflow.
pub fn parse_duration(input: &str) -> Result<u64> {
    const SYNTAX: &str = "Use a time limit such as 01:30:00 or 45m.";
    const OVERFLOW: &str = "The time limit is too large.";
    let mut rest = input.trim();
    let mut total = 0_u64;
    let mut add = |digits: &str, unit: u64| -> Result<()> {
        ensure!(
            !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()),
            SYNTAX
        );
        let value = digits.parse::<u64>().context(OVERFLOW)?;
        total = total
            .checked_add(value.checked_mul(unit).context(OVERFLOW)?)
            .context(OVERFLOW)?;
        Ok(())
    };
    if rest.contains(':') {
        let mut parts = rest.split(':');
        add(parts.next().context(SYNTAX)?, 3600)?;
        for unit in [60, 1] {
            let digits = parts.next().context(SYNTAX)?;
            ensure!(
                digits.len() == 2 && digits < "60",
                "Minutes and seconds must be 00–59."
            );
            add(digits, unit)?;
        }
        ensure!(parts.next().is_none(), SYNTAX);
    } else {
        let mut previous = u64::MAX;
        while !rest.is_empty() {
            let end = rest.find(|c: char| !c.is_ascii_digit()).context(SYNTAX)?;
            let unit = match rest.as_bytes()[end] {
                b'd' => 86_400,
                b'h' => 3600,
                b'm' => 60,
                b's' => 1,
                _ => bail!(SYNTAX),
            };
            ensure!(
                unit < previous,
                "Use units in descending order, such as 1h30m."
            );
            add(&rest[..end], unit)?;
            previous = unit;
            rest = rest[end + 1..].trim_start();
        }
    }
    ensure!(total > 0, "Enter a positive time limit.");
    Ok(total)
}

/// Status is the label visible in the table, including a running guest's role.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Status {
    /// Running with dedicated capacity.
    Running,
    /// Waiting for scheduling.
    Pending,
    /// Running on borrowed GPU capacity.
    Guest,
    /// Interrupted by the scheduler.
    Preempted,
    /// Interrupted to free lent capacity.
    Reclaimed,
    /// Finished successfully.
    Completed,
    /// Finished with an error or exceeded a limit.
    Failed,
    /// Stopped by a cancellation request.
    Cancelled,
}

impl Status {
    /// All visible statuses in their filter-menu order.
    pub const ALL: [Self; 8] = [
        Self::Running,
        Self::Pending,
        Self::Guest,
        Self::Preempted,
        Self::Reclaimed,
        Self::Completed,
        Self::Failed,
        Self::Cancelled,
    ];

    /// Name shown in the job table and preview.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Running => "Running",
            Self::Pending => "Pending",
            Self::Guest => "Guest",
            Self::Preempted => "Preempted",
            Self::Reclaimed => "Reclaimed",
            Self::Completed => "Completed",
            Self::Failed => "Failed",
            Self::Cancelled => "Cancelled",
        }
    }
}

impl JobRecord {
    /// Convert scheduler state and GPU role into a display status.
    #[must_use]
    pub fn status(&self) -> Status {
        match self.state {
            JobState::Running if self.gpu_role == Some(GpuRole::SpareGuest) => Status::Guest,
            JobState::Running => Status::Running,
            JobState::Pending => Status::Pending,
            JobState::Preempted => Status::Preempted,
            JobState::Reclaimed => Status::Reclaimed,
            JobState::Completed => Status::Completed,
            JobState::Failed => Status::Failed,
            JobState::Cancelled => Status::Cancelled,
        }
    }

    /// Return the numeric job and optional array task in one sortable word.
    /// The low word reserves zero for a missing task. For noncanonical spellings
    /// or overflow, callers must use the general comparator for the pair.
    #[must_use]
    pub fn packed_id(&self) -> Option<u64> {
        fn part(text: &str) -> Option<u32> {
            if text.starts_with('+') || (text.len() > 1 && text.starts_with('0')) {
                return None;
            }
            text.parse().ok()
        }
        let (job, task) = if let Some((job, task)) = self.id.split_once('_') {
            (part(job)?, part(task)?.checked_add(1)?)
        } else {
            (part(&self.id)?, 0)
        };
        Some((u64::from(job) << 32) | u64::from(task))
    }
}

/// Predicates applied together to queue records.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobFilter {
    /// Case-insensitive substring of name, ID, username or placement.
    pub search: String,
    /// Accepted display statuses. Empty accepts all statuses.
    pub states: BTreeSet<Status>,
    /// Exact partition, when selected.
    pub partition: Option<String>,
}

impl JobFilter {
    /// Check whether a record satisfies every active predicate.
    #[must_use]
    pub fn matches(&self, job: &JobRecord) -> bool {
        (self.states.is_empty() || self.states.contains(&job.status())) && self.in_scope(job)
    }

    /// Match text and partition only, for counts across all states.
    #[must_use]
    pub fn in_scope(&self, job: &JobRecord) -> bool {
        if self.partition.as_ref().is_some_and(|p| p != &job.partition) {
            return false;
        }
        let search = self.search.trim();
        search.is_empty()
            || [&job.id, &job.name, &job.user]
                .into_iter()
                .chain(&job.nodes)
                .any(|v| {
                    if search.is_ascii() && v.is_ascii() {
                        v.as_bytes()
                            .windows(search.len())
                            .any(|w| w.eq_ignore_ascii_case(search.as_bytes()))
                    } else {
                        v.to_lowercase().contains(&search.to_lowercase())
                    }
                })
    }
}

/// A sortable column in the job table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Column {
    /// Scheduler ID.
    Id,
    /// Job name.
    Name,
    /// Submitting user.
    User,
    /// Job partition.
    Partition,
    /// Display status.
    State,
    /// Allocated node names or host ranges.
    Nodes,
    /// CPU count, then GPU count.
    Resources,
    /// GPU count, then model.
    Gpu,
    /// Memory request.
    Memory,
    /// Elapsed time, then time limit.
    Elapsed,
    /// Scheduler priority.
    Priority,
    /// Actual start time.
    Started,
}

impl Column {
    /// All columns in their display order.
    pub const ALL: [Self; 12] = [
        Self::Name,
        Self::Id,
        Self::State,
        Self::User,
        Self::Partition,
        Self::Nodes,
        Self::Resources,
        Self::Gpu,
        Self::Memory,
        Self::Priority,
        Self::Started,
        Self::Elapsed,
    ];

    /// Header text shown for the column.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Id => "ID",
            Self::Name => "Job",
            Self::User => "User",
            Self::Partition => "Partition",
            Self::State => "State",
            Self::Nodes => "Placement",
            Self::Resources => "CPUs",
            Self::Gpu => "GPU",
            Self::Memory => "Memory",
            Self::Elapsed => "Elapsed / Limit",
            Self::Priority => "Priority",
            Self::Started => "Start time",
        }
    }
}

// Compare job IDs and array task indices numerically, preserving non-numeric IDs.
fn id_parts(id: &str) -> impl Iterator<Item = (Option<u64>, &str)> {
    id.split('_').map(|part| (part.parse().ok(), part))
}

/// Sort records by the requested column, with ascending job ID as a tiebreaker.
pub fn sort_jobs(jobs: &mut [&JobRecord], column: Column, descending: bool) {
    jobs.sort_by(|a, b| compare_jobs(a, b, column, descending));
}

/// Compare two records using the same order as the job table.
#[must_use]
pub fn compare_jobs(
    a: &JobRecord,
    b: &JobRecord,
    column: Column,
    descending: bool,
) -> std::cmp::Ordering {
    let order = match column {
        Column::Id => id_parts(&a.id).cmp(id_parts(&b.id)),
        Column::Name => a.name.cmp(&b.name),
        Column::User => a.user.cmp(&b.user),
        Column::Partition => a.partition.cmp(&b.partition),
        Column::State => a.status().cmp(&b.status()),
        Column::Nodes => a.nodes.cmp(&b.nodes),
        Column::Resources => (a.cpus, a.gpus).cmp(&(b.cpus, b.gpus)),
        Column::Gpu => (a.gpus, &a.gpu_type).cmp(&(b.gpus, &b.gpu_type)),
        Column::Memory => a.memory_gb.cmp(&b.memory_gb),
        Column::Elapsed => {
            (a.elapsed_secs, a.time_limit_secs).cmp(&(b.elapsed_secs, b.time_limit_secs))
        }
        Column::Priority => a.priority.cmp(&b.priority),
        Column::Started => a.started_at.cmp(&b.started_at),
    };
    let order = if descending { order.reverse() } else { order };
    order.then_with(|| {
        if a.id == b.id {
            std::cmp::Ordering::Equal
        } else {
            id_parts(&a.id).cmp(id_parts(&b.id))
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_omits_commands_environment_and_inspector_text() -> Result<()> {
        let spec = JobSpec {
            name: "sample".into(),
            command: "run private-command".into(),
            checkpoint_cmd: Some("save private-checkpoint".into()),
            working_dir: "private-directory".into(),
            env: [("PRIVATE_VARIABLE".into(), "private-value".into())].into(),
            ..JobSpec::default()
        };
        let rendered = format!("{spec:?}");
        assert!(rendered.contains("sample") && rendered.contains("cpus"));
        for private in [
            "private-command",
            "private-checkpoint",
            "private-directory",
            "PRIVATE_VARIABLE",
            "private-value",
        ] {
            assert!(!rendered.contains(private));
        }
        let serialized = serde_json::to_value(&spec)?;
        assert_eq!(serialized["env"]["PRIVATE_VARIABLE"], "private-value");
        let detail = JobDetail {
            record: JobRecord {
                id: "42".into(),
                name: spec.name.clone(),
                user: "operator".into(),
                partition: "main".into(),
                state: JobState::Running,
                priority: 0,
                nodes: vec![],
                cpus: spec.cpus,
                gpus: 0,
                gpu_type: None,
                gpu_role: None,
                memory_gb: spec.memory_gb,
                elapsed_secs: 10,
                time_limit_secs: spec.time_limit_secs,
                reclaim_reason: None,
                submitted_at: 1,
                started_at: Some(2),
            },
            spec,
            why_summary: Some("private-explanation".into()),
            why_suggestions: vec!["private-suggestion".into()],
            events: vec![JobEvent {
                timestamp: 1,
                job_id: "42".into(),
                kind: "started".into(),
                message: "private-event".into(),
            }],
            log_tail: vec!["private-log".into()],
        };
        let rendered = format!("{detail:?}");
        assert!(rendered.contains("42") && rendered.contains("Running"));
        assert!(!rendered.contains("private-"));
        assert_eq!(serde_json::to_value(&detail)?["log_tail"][0], "private-log");
        Ok(())
    }

    #[test]
    fn durations_parse_and_reject_invalid_or_overflowing_totals() {
        for (raw, expected) in [
            ("01:30:00", 5400),
            ("32:00:01", 115201),
            ("45m", 2700),
            (" 1d2h 3m4s ", 93784),
            ("90s", 90),
            ("18446744073709551615s", u64::MAX),
        ] {
            assert_eq!(parse_duration(raw).unwrap(), expected, "{raw}");
        }
        for raw in [
            "",
            "0m",
            "00:00:00",
            "90",
            "1:00",
            "0:60:00",
            "01:00:60",
            "1:00:01:02",
            "1h2h",
            "1m5h",
            "2π",
            "1h0",
            "2.5m",
            "-2m",
            "18446744073709551616s",
            "18446744073709551615h",
            "5124095576030431:00:16",
        ] {
            assert!(parse_duration(raw).is_err(), "{raw}");
        }
    }

    #[test]
    fn environment_preserves_literal_values_and_requires_unique_keys() {
        let env = parse_env("K1=  sample = value \r\n\r\n_TEST=\n").unwrap();
        assert_eq!(env["K1"], "  sample = value ");
        assert_eq!(env["_TEST"], "");
        for raw in ["K", "=x", "AB-C=1", "2ND=x", "K=1\nK=2", "K=\0"] {
            assert!(parse_env(raw).is_err(), "{raw}");
        }
    }

    #[test]
    fn spec_checks_commands_resources_and_programmatic_environment() {
        let valid = JobSpec {
            name: "train".into(),
            command: "python 'with spaces.py'".into(),
            ..Default::default()
        };
        valid.validate().unwrap();
        JobSpec {
            gpus: 1,
            spare: true,
            ..valid.clone()
        }
        .validate()
        .unwrap();
        for invalid in [
            JobSpec {
                name: " ".into(),
                ..valid.clone()
            },
            JobSpec {
                partition: String::new(),
                ..valid.clone()
            },
            JobSpec {
                command: "'' arg".into(),
                ..valid.clone()
            },
            JobSpec {
                command: "echo 'oops".into(),
                ..valid.clone()
            },
            JobSpec {
                nodes: 0,
                ..valid.clone()
            },
            JobSpec {
                cpus: 0,
                ..valid.clone()
            },
            JobSpec {
                memory_gb: 0,
                ..valid.clone()
            },
            JobSpec {
                time_limit_secs: 0,
                ..valid.clone()
            },
            JobSpec {
                spare: true,
                ..valid.clone()
            },
            JobSpec {
                gpu_type: Some("H100".into()),
                ..valid.clone()
            },
            JobSpec {
                env: [("a=b".into(), "x".into())].into(),
                ..valid
            },
        ] {
            assert!(invalid.validate().is_err(), "{invalid:?}");
        }
    }

    fn job(id: &str) -> JobRecord {
        JobRecord {
            id: id.into(),
            name: "sweep-lr".into(),
            user: "Søren".into(),
            partition: "sweep".into(),
            state: JobState::Running,
            priority: 10,
            nodes: vec!["orion-01".into(), "lyra-02".into()],
            cpus: 8,
            gpus: 1,
            gpu_type: Some("H100".into()),
            gpu_role: Some(GpuRole::SpareGuest),
            memory_gb: 32,
            elapsed_secs: 12,
            time_limit_secs: 600,
            reclaim_reason: None,
            submitted_at: 1,
            started_at: Some(3),
        }
    }

    #[test]
    fn search_combines_visible_status_and_partition_with_any_search_field() {
        let mut row = job("314");
        let mut filter = JobFilter {
            partition: Some("sweep".into()),
            states: [Status::Guest, Status::Pending].into(),
            ..Default::default()
        };
        for query in ["14", " SWEEP-LR ", "SØRE", "LYRA", ""] {
            filter.search = query.into();
            assert!(filter.matches(&row));
        }
        row.state = JobState::Pending;
        assert!(filter.matches(&row));
        row.state = JobState::Reclaimed;
        assert_eq!(row.status(), Status::Reclaimed);
        assert!(!filter.matches(&row));
        filter.states.clear();
        assert!(filter.matches(&row));
        row.partition = "main".into();
        assert!(!filter.matches(&row));
    }

    #[test]
    fn sort_orders_ids_numerically_and_breaks_resource_ties_by_id() {
        let mut rows = [job("10_10"), job("10_2"), job("9")];
        rows[1].memory_gb = 64;
        let mut refs = rows.each_ref();
        sort_jobs(&mut refs, Column::Id, false);
        assert_eq!(refs.map(|r| r.id.as_str()), ["9", "10_2", "10_10"]);
        sort_jobs(&mut refs, Column::Id, true);
        assert_eq!(refs.map(|r| r.id.as_str()), ["10_10", "10_2", "9"]);
        sort_jobs(&mut refs, Column::Memory, true);
        assert_eq!(refs.map(|r| r.id.as_str()), ["10_2", "9", "10_10"]);
    }
}
