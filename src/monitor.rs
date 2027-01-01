//! A single queue and telemetry read for either desktop surface.
use crate::{client::PurrClient, model::*};
use anyhow::{Context, Result};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::time::timeout;

const AUX_TIMEOUT: Duration = Duration::from_secs(3);
/// Overall scheduler read deadline. It covers successive CLI calls.
pub const READ_TIMEOUT: Duration = Duration::from_secs(22);

/// Queue state plus independently available resource telemetry.
#[derive(Default)]
pub struct Snapshot {
    /// Job records from the last successful queue response.
    pub jobs: Vec<JobRecord>,
    /// Per-device data, empty if the scheduler returned none or GPU reads failed.
    pub gpus: Vec<GpuSlot>,
    /// Diagnostic for an unavailable GPU read.
    pub gpu_error: Option<String>,
    /// Total effective CPU capacity, when known.
    pub cpus: Option<u32>,
    /// Monotonic completion time of the last successful queue response.
    pub synced: Option<Instant>,
}

impl Snapshot {
    fn new(mut jobs: Vec<JobRecord>, cards: Result<Vec<GpuSlot>>, cpus: Option<u32>) -> Self {
        let (gpus, gpu_error) = match cards {
            Ok(gpus) => (gpus, None),
            Err(e) => (Vec::new(), Some(e.to_string())),
        };
        // Keep controller-provided roles if per-card telemetry is unavailable.
        let mut roles = HashMap::new();
        for card in &gpus {
            if let Some(guest) = &card.guest_job {
                roles.insert(guest, GpuRole::SpareGuest);
                if let Some(owner) = &card.owner_job {
                    roles.entry(owner).or_insert(GpuRole::OwnerLending);
                }
            }
        }
        for job in &mut jobs {
            if job.state == JobState::Running
                && let Some(role) = roles.get(&job.id)
            {
                job.gpu_role = Some(*role);
            }
        }
        Self {
            jobs,
            gpus,
            gpu_error,
            cpus,
            synced: Some(Instant::now()),
        }
    }
}

/// Latest successful snapshot and current queue error, if any.
#[derive(Clone, Default)]
pub struct Feed {
    /// Shared immutable queue. A failed poll leaves it in place.
    pub snapshot: Arc<Snapshot>,
    /// Diagnostic kept inside the original reader process.
    pub offline: Option<String>,
}

/// Advance the shared retry floor. A successful read restores the requested interval.
#[must_use]
pub fn next_delay(interval: Duration, offline: bool, consecutive_failures: &mut u32) -> Duration {
    if !offline {
        *consecutive_failures = 0;
        return interval;
    }
    *consecutive_failures = consecutive_failures.saturating_add(1).min(4);
    interval.max(Duration::from_secs(1 << *consecutive_failures))
}

/// Read and combine scheduler data while caching CPU capacity.
#[derive(Default)]
pub struct Reader {
    filter: JobFilter,
    capacity: Option<u32>,
    checked: Option<Instant>,
}

impl Reader {
    /// Read the active queue without requesting history from the CLI.
    #[must_use]
    pub fn live() -> Self {
        Self {
            filter: JobFilter {
                states: [Status::Running, Status::Guest, Status::Pending].into(),
                ..JobFilter::default()
            },
            ..Self::default()
        }
    }

    /// Read and filter the queue without collecting resource telemetry.
    ///
    /// # Errors
    ///
    /// Returns an error when the scheduler read fails or exceeds the deadline.
    pub async fn read_queue(&self, client: &dyn PurrClient) -> Result<Vec<JobRecord>> {
        timeout(READ_TIMEOUT, client.list_jobs(self.filter.clone()))
            .await
            .context("The purr queue did not respond")?
    }

    /// Read the queue and join available CPU and GPU telemetry.
    ///
    /// # Errors
    ///
    /// Returns an error when the queue read fails or exceeds the read deadline.
    /// An unavailable auxiliary result leaves its own data absent.
    pub async fn read(&mut self, client: &dyn PurrClient) -> Result<Snapshot> {
        let capacity_due = self.checked.is_none_or(|t| t.elapsed().as_secs() >= 30);
        let jobs = self.read_queue(client);
        let telemetry = async {
            let (cards, total) = tokio::join!(timeout(AUX_TIMEOUT, client.list_gpus()), async {
                if capacity_due {
                    timeout(AUX_TIMEOUT, client.total_cpus()).await.ok()?.ok()?
                } else {
                    self.capacity
                }
            });
            Ok::<_, anyhow::Error>((
                cards.context("GPU telemetry timed out").and_then(|r| r),
                total,
            ))
        };
        let (jobs, (cards, total)) = tokio::try_join!(jobs, telemetry)?;
        if capacity_due {
            self.capacity = total;
            self.checked = Some(Instant::now());
        }
        Ok(Snapshot::new(jobs, cards, self.capacity))
    }
}

impl Feed {
    /// Publish a successful read or retain it alongside the new error.
    pub fn update(&mut self, result: Result<Snapshot>) {
        match result {
            Ok(snapshot) => {
                self.snapshot = Arc::new(snapshot);
                self.offline = None;
            }
            Err(error) => self.offline = Some(format!("{error:#}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::MockPurrClient;
    #[tokio::test]
    async fn missing_gpu_telemetry_keeps_queue_and_controller_roles() -> Result<()> {
        let jobs = MockPurrClient::default()
            .list_jobs(JobFilter::default())
            .await?;
        let result = Snapshot::new(
            jobs.clone(),
            Err(anyhow::anyhow!("Unavailable over HTTP")),
            Some(256),
        );
        assert_eq!(result.jobs, jobs);
        assert_eq!(result.cpus, Some(256));
        assert_eq!(result.gpu_error.as_deref(), Some("Unavailable over HTTP"));
        assert!(result.gpus.is_empty());
        Ok(())
    }
}
