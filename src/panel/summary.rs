use std::cmp::Ordering;

use serde::Serialize;

use crate::model::{JobRecord, Status};
use crate::monitor::Snapshot;

const JOB_LIMIT: usize = 5;
const CARD_LIMIT: usize = 16;

/// Compact queue counts and bounded rows.
#[derive(Serialize)]
pub struct Summary {
    /// Running jobs, including guests.
    pub running: usize,
    /// Jobs waiting for placement.
    pub pending: usize,
    /// Running jobs using borrowed capacity.
    pub guests: usize,
    /// CPUs allocated to running jobs.
    pub cpus: u64,
    /// Effective CPU capacity across controller-visible nodes, when known.
    pub total_cpus: Option<u32>,
    /// GPUs with at least one attached job, when known.
    pub allocated_gpus: Option<usize>,
    /// Physical GPU count, when known.
    pub total_gpus: Option<usize>,
    /// Individual GPU meters. At most sixteen cards are included.
    pub cards: Vec<Card>,
    /// At most five running or waiting jobs.
    pub jobs: Vec<Job>,
}

/// Utilization readings for one physical card.
#[derive(Serialize)]
pub struct Card {
    /// Owner compute percentage, when measured.
    pub owner: Option<f32>,
    /// Guest compute percentage, when measured.
    pub guest: Option<f32>,
}

/// A single-line job preview without command, user or log fields.
#[derive(Serialize)]
pub struct Job {
    /// Scheduler ID as displayed in the preview.
    pub id: String,
    /// Single-line job name.
    pub name: String,
    /// Display status.
    pub status: &'static str,
    /// Elapsed runtime in seconds.
    pub elapsed: u64,
    /// Requested runtime in seconds.
    pub limit: u64,
}

pub(super) fn summarize(snapshot: &Snapshot) -> Summary {
    let mut running = 0;
    let mut pending = 0;
    let mut guests = 0;
    let mut cpus = 0;
    let mut preview = Preview::default();
    for (position, job) in snapshot.jobs.iter().enumerate() {
        let status = job.status();
        match status {
            Status::Running | Status::Guest => {
                running += 1;
                guests += usize::from(status == Status::Guest);
                cpus += u64::from(job.cpus);
            }
            Status::Pending => pending += 1,
            Status::Preempted
            | Status::Reclaimed
            | Status::Completed
            | Status::Failed
            | Status::Cancelled => continue,
        }
        preview.observe(Row::new(job, status, position));
    }

    let gpus = &snapshot.gpus;
    let known = snapshot.synced.is_some() && snapshot.gpu_error.is_none();
    let total_gpus = known.then_some(gpus.len());
    let allocated_gpus = known.then(|| {
        gpus.iter()
            .filter(|card| card.owner_job.is_some() || card.guest_job.is_some())
            .count()
    });
    let cards = if known && gpus.len() <= CARD_LIMIT {
        gpus.iter()
            .map(|card| {
                let sample = |percent: f32| {
                    (card.measured && percent.is_finite()).then(|| percent.clamp(0., 100.))
                };
                Card {
                    owner: sample(card.owner_util_pct),
                    guest: sample(card.guest_util_pct),
                }
            })
            .collect()
    } else {
        Vec::new()
    };

    Summary {
        running,
        pending,
        guests,
        cpus,
        total_cpus: snapshot.cpus,
        allocated_gpus,
        total_gpus,
        cards,
        jobs: preview.finish(),
    }
}

type IdPart<'a> = (Option<u64>, &'a str);

fn id_part(part: &str) -> IdPart<'_> {
    (part.parse().ok(), part)
}

#[derive(Clone, Copy)]
struct Row<'a> {
    job: &'a JobRecord,
    status: Status,
    position: usize,
    base: IdPart<'a>,
    task: Option<IdPart<'a>>,
    suffix: Option<&'a str>,
}

impl<'a> Row<'a> {
    fn new(job: &'a JobRecord, status: Status, position: usize) -> Self {
        let mut parts = job.id.splitn(3, '_');
        Self {
            job,
            status,
            position,
            base: id_part(parts.next().unwrap_or_default()),
            task: parts.next().map(id_part),
            suffix: parts.next(),
        }
    }

    fn cmp(&self, other: &Self) -> Ordering {
        // The table compares numeric parts first, then their raw spelling.
        // Cache the usual job and array task components on arrival.
        other
            .base
            .cmp(&self.base)
            .then_with(|| other.task.cmp(&self.task))
            .then_with(|| {
                if self.suffix == other.suffix {
                    return Ordering::Equal;
                }
                let parts = |suffix: Option<&'a str>| {
                    suffix
                        .into_iter()
                        .flat_map(|tail| tail.split('_').map(id_part))
                };
                parts(other.suffix).cmp(parts(self.suffix))
            })
            .then_with(|| self.position.cmp(&other.position))
    }

    fn into_job(self) -> Job {
        Job {
            id: label(&self.job.id, 64),
            name: label(&self.job.name, 80),
            status: self.status.label(),
            elapsed: self.job.elapsed_secs,
            limit: self.job.time_limit_secs,
        }
    }
}

#[derive(Default)]
struct Newest<'a> {
    rows: [Option<Row<'a>>; JOB_LIMIT],
}

impl<'a> Newest<'a> {
    fn insert(&mut self, row: Row<'a>) {
        // The occupied slots are the first JOB_LIMIT rows of the sorted input
        // prefix. Inserting before the first greater rank and truncating the
        // last slot maintains this invariant, including when all slots are full.
        if let Some(index) = self
            .rows
            .iter()
            .position(|slot| slot.is_none_or(|current| row.cmp(&current).is_lt()))
        {
            self.rows.copy_within(index..JOB_LIMIT - 1, index + 1);
            self.rows[index] = Some(row);
        }
    }
}

#[derive(Default)]
struct Preview<'a> {
    latest: Newest<'a>,
    pending: Option<Row<'a>>,
    guest: Option<Row<'a>>,
}

impl<'a> Preview<'a> {
    fn observe(&mut self, row: Row<'a>) {
        let reserved = match row.status {
            Status::Pending => Some(&mut self.pending),
            Status::Guest => Some(&mut self.guest),
            Status::Running
            | Status::Preempted
            | Status::Reclaimed
            | Status::Completed
            | Status::Failed
            | Status::Cancelled => None,
        };
        if let Some(reserved) = reserved
            && reserved.is_none_or(|current| row.cmp(&current).is_lt())
        {
            *reserved = Some(row);
        }
        self.latest.insert(row);
    }

    fn finish(self) -> Vec<Job> {
        let reserved = [self.pending, self.guest];
        let fill_count = JOB_LIMIT - reserved.iter().flatten().count();
        // Removing at most the reservation count from the newest five leaves
        // every eligible filler. Identity is input position, including ties.
        let fillers = self
            .latest
            .rows
            .into_iter()
            .flatten()
            .filter(|row| {
                reserved
                    .iter()
                    .flatten()
                    .all(|r| r.position != row.position)
            })
            .take(fill_count);
        let mut output = Newest::default();
        for row in reserved.into_iter().flatten().chain(fillers) {
            output.insert(row);
        }
        output
            .rows
            .into_iter()
            .flatten()
            .map(Row::into_job)
            .collect()
    }
}

fn label(text: &str, limit: usize) -> String {
    let mut out = String::new();
    for (i, c) in text.chars().enumerate() {
        if i == limit {
            out.pop();
            out.push('…');
            break;
        }
        // Keep labels on one line and remove explicit text direction controls.
        out.push(match c {
            '\u{061c}'
            | '\u{200e}'
            | '\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2066}'..='\u{2069}' => ' ',
            c if c.is_whitespace() || c.is_control() => ' ',
            c => c,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Column, GpuRole, GpuSlot, JobState, compare_jobs, sort_jobs};
    use serde_json::{json, to_value};
    use std::time::Instant;

    fn job(id: &str, state: JobState) -> JobRecord {
        JobRecord {
            id: id.into(),
            name: "assemble".into(),
            user: "operator".into(),
            partition: "main".into(),
            state,
            priority: 0,
            nodes: vec!["node0".into()],
            cpus: 2,
            gpus: 1,
            gpu_type: None,
            gpu_role: None,
            memory_gb: 8,
            elapsed_secs: 12,
            time_limit_secs: 3600,
            reclaim_reason: None,
            submitted_at: 1,
            started_at: Some(2),
        }
    }

    fn card(owner: Option<&str>, guest: Option<&str>) -> GpuSlot {
        GpuSlot {
            node: "node0".into(),
            index: 0,
            model: "H100".into(),
            owner_job: owner.map(str::to_owned),
            guest_job: guest.map(str::to_owned),
            measured: true,
            owner_util_pct: 45.,
            guest_util_pct: 32.5,
            idle_measured: false,
            idle_secs: 0,
            lend_enabled: true,
        }
    }

    fn check_against_full_sort(jobs: Vec<JobRecord>) {
        let snapshot = Snapshot {
            jobs,
            ..Snapshot::default()
        };
        let mut active: Vec<_> = snapshot
            .jobs
            .iter()
            .filter(|job| job.state.is_active())
            .collect();
        sort_jobs(&mut active, Column::Id, true);
        let reserved = [Status::Pending, Status::Guest]
            .map(|status| active.iter().position(|job| job.status() == status));
        let mut indices: Vec<_> = reserved.into_iter().flatten().collect();
        indices.extend(
            (0..active.len())
                .filter(|&index| !reserved.contains(&Some(index)))
                .take(JOB_LIMIT - indices.len()),
        );
        indices.sort_unstable();

        let summary = summarize(&snapshot);
        assert_eq!(summary.jobs.len(), indices.len());
        for (selected, index) in summary.jobs.iter().zip(indices) {
            let expected = active[index];
            assert_eq!(selected.id, label(&expected.id, 64));
            assert_eq!(selected.name, label(&expected.name, 80));
            assert_eq!(selected.status, expected.status().label());
            assert_eq!(selected.elapsed, expected.elapsed_secs);
            assert_eq!(selected.limit, expected.time_limit_secs);
        }
    }

    #[test]
    fn cached_id_rank_matches_table_order_for_extended_and_duplicate_ids() {
        let ids = [
            "",
            "_",
            "+2",
            "002",
            "2",
            "2",
            "10",
            "2_",
            "2_0",
            "2_00",
            "2_2",
            "2_10",
            "2_2_010",
            "2_2_2",
            "2_2_",
            "2_2__9",
            "2_label",
            "2_2_label",
            "batch-β",
            "18446744073709551615",
            "18446744073709551616",
        ];
        let jobs: Vec<_> = ids
            .into_iter()
            .map(|id| job(id, JobState::Running))
            .collect();
        for (i, left) in jobs.iter().enumerate() {
            for (j, right) in jobs.iter().enumerate() {
                assert_eq!(
                    Row::new(left, left.status(), i).cmp(&Row::new(right, right.status(), j)),
                    compare_jobs(left, right, Column::Id, true).then_with(|| i.cmp(&j)),
                    "inputs {i} and {j}: {:?} and {:?}",
                    left.id,
                    right.id,
                );
            }
        }
    }

    #[test]
    fn bounded_preview_matches_full_sort_for_all_short_input_words() {
        use JobState::*;
        let mut guest = job("2", Running);
        guest.gpu_role = Some(GpuRole::SpareGuest);
        let choices = [
            job("2", Running),
            job("2", Pending),
            guest,
            job("2_10", Running),
            job("99", Completed),
        ];
        for len in 0..=6 {
            for mut choice in 0..choices.len().pow(len) {
                let jobs = (0..len)
                    .map(|position| {
                        let mut job = choices[choice % choices.len()].clone();
                        choice /= choices.len();
                        job.name = format!("occurrence-{position}");
                        job.elapsed_secs = u64::from(position);
                        job
                    })
                    .collect();
                check_against_full_sort(jobs);
            }
        }
    }

    #[test]
    fn bounded_preview_keeps_outside_reservations_across_large_permutations() {
        const COUNT: usize = 1 << 14;
        let jobs = |step: usize| {
            (0..COUNT)
                .map(|position| {
                    // Odd steps permute the indices modulo COUNT.
                    let rank = (position * step) % COUNT;
                    let mut record = match rank {
                        0 => job("2_2_2", JobState::Pending),
                        1 => job("2_2_10", JobState::Running),
                        _ => job(&format!("4_{}", rank / 2), JobState::Running),
                    };
                    if rank == 1 {
                        record.gpu_role = Some(GpuRole::SpareGuest);
                    }
                    record.name = format!("occurrence-{position}");
                    record
                })
                .collect()
        };
        for step in [1, COUNT - 1, 4051] {
            check_against_full_sort(jobs(step));
        }
    }

    #[test]
    fn preview_keeps_a_pending_job_and_a_guest_in_numeric_order() {
        use JobState::*;
        let mut jobs = vec![
            job("12_2", Running),
            job("4", Running),
            job("8", Pending),
            job("40", Completed),
            job("12_12", Running),
            job("13_2", Running),
            job("11", Running),
            job("6", Running),
            job("9", Running),
            job("7", Pending),
            job("41", Reclaimed),
        ];
        for job in &mut jobs {
            if ["6", "9"].contains(&job.id.as_str()) {
                job.gpu_role = Some(GpuRole::SpareGuest);
            }
        }
        let summary = summarize(&Snapshot {
            jobs,
            ..Snapshot::default()
        });
        assert_eq!(
            (summary.running, summary.pending, summary.guests),
            (7, 2, 2)
        );
        assert_eq!(summary.cpus, 14);
        assert_eq!(
            summary
                .jobs
                .iter()
                .map(|job| (job.id.as_str(), job.status))
                .collect::<Vec<_>>(),
            [
                ("13_2", "Running"),
                ("12_12", "Running"),
                ("12_2", "Running"),
                ("9", "Guest"),
                ("8", "Pending")
            ]
        );
    }

    #[test]
    fn panel_json_has_only_public_readings_and_preserves_missing_samples() {
        let mut running = job("42", JobState::Running);
        running.name = "assemble <run>\n\u{202e}α".into();
        let snapshot = Snapshot {
            jobs: vec![running],
            gpus: vec![
                card(Some("42"), Some("43")),
                GpuSlot {
                    measured: false,
                    ..card(Some("44"), None)
                },
                GpuSlot {
                    owner_util_pct: -1.,
                    guest_util_pct: f32::NAN,
                    ..card(None, None)
                },
            ],
            cpus: Some(32),
            synced: Some(Instant::now()),
            ..Snapshot::default()
        };
        assert_eq!(
            to_value(summarize(&snapshot)).unwrap(),
            json!({
                "running": 1, "pending": 0, "guests": 0, "cpus": 2, "total_cpus": 32,
                "allocated_gpus": 2, "total_gpus": 3,
                "cards": [
                    {"owner": 45.0, "guest": 32.5},
                    {"owner": null, "guest": null},
                    {"owner": 0.0, "guest": null}
                ],
                "jobs": [
                    {"id": "42", "name": "assemble <run>  α", "status": "Running",
                     "elapsed": 12, "limit": 3600}
                ]
            })
        );
        assert_eq!(label(&"α".repeat(81), 80), format!("{}…", "α".repeat(79)));
    }

    #[test]
    fn gpu_capacity_distinguishes_unknown_empty_and_many_cards() {
        let mut snapshot = Snapshot::default();
        assert_eq!(summarize(&snapshot).total_gpus, None);
        snapshot.synced = Some(Instant::now());
        assert_eq!(summarize(&snapshot).total_gpus, Some(0));
        assert_eq!(summarize(&snapshot).allocated_gpus, Some(0));
        snapshot.gpus = vec![card(None, Some("42")); CARD_LIMIT + 1];
        let summary = summarize(&snapshot);
        assert_eq!(summary.allocated_gpus, Some(CARD_LIMIT + 1));
        assert!(summary.cards.is_empty());
        snapshot.gpu_error = Some("unavailable".into());
        let summary = summarize(&snapshot);
        assert_eq!(summary.total_gpus, None);
        assert_eq!(summary.allocated_gpus, None);
        assert!(summary.cards.is_empty());
    }
}
