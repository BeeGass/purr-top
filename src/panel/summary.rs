use crate::model::{Column, JobRecord, Status, sort_jobs};
use serde::Serialize;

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
    let mut active = Vec::new();
    for job in &snapshot.jobs {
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
        active.push(job);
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
        jobs: preview(active),
    }
}

fn preview(mut active: Vec<&JobRecord>) -> Vec<Job> {
    sort_jobs(&mut active, Column::Id, true);
    // Reserve the newest waiting job and guest before filling the remaining rows.
    let reserved = [Status::Pending, Status::Guest]
        .map(|status| active.iter().position(|job| job.status() == status));
    let mut indices: Vec<_> = reserved.into_iter().flatten().collect();
    indices.extend(
        (0..active.len())
            .filter(|&index| !reserved.contains(&Some(index)))
            .take(JOB_LIMIT - indices.len()),
    );
    indices.sort_unstable();
    indices
        .into_iter()
        .map(|index| {
            let job = active[index];
            Job {
                id: label(&job.id, 64),
                name: label(&job.name, 80),
                status: job.status().label(),
                elapsed: job.elapsed_secs,
                limit: job.time_limit_secs,
            }
        })
        .collect()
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
    use crate::model::{GpuRole, GpuSlot, JobState};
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
