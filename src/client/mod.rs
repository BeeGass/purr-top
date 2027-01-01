//! Async client contract and backend selection.

/// Adapter for a local purr executable or WSL.
pub mod cli;
/// Read-only adapter for the purr HTTPS gateway.
pub mod http;
/// In-memory scheduler for demonstrations and tests.
pub mod mock;

use std::{env, pin::Pin, sync::Arc};

use anyhow::Result;
use async_trait::async_trait;
use futures_util::Stream;

use crate::model::{GpuSlot, JobDetail, JobEvent, JobFilter, JobRecord, JobSpec};

pub use cli::CliPurrClient;
pub use http::HttpPurrClient;
pub use mock::MockPurrClient;

/// Backend selected by either executable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// In-memory simulation.
    Mock,
    /// Controller access through the native purr commands.
    Cli,
    /// Read-only access through the HTTPS gateway.
    Http,
}

impl Mode {
    /// Resolve a backend flag.
    ///
    /// # Errors
    ///
    /// Returns an error for a name other than `mock`, `cli` or `http`.
    pub fn parse(backend: &str) -> Result<Self> {
        match backend {
            "mock" => Ok(Self::Mock),
            "cli" => Ok(Self::Cli),
            "http" => Ok(Self::Http),
            unknown => anyhow::bail!("Unknown backend '{unknown}'. Choose mock, cli or http."),
        }
    }

    /// Create the client using the environment for backend-specific configuration.
    ///
    /// # Errors
    ///
    /// Returns an error for WSL with a non-CLI backend or invalid HTTPS configuration.
    pub fn client(self, wsl: bool) -> Result<Arc<dyn PurrClient>> {
        anyhow::ensure!(!wsl || self == Self::Cli, "--wsl requires the CLI backend");
        let binary = env::var_os("PURR_BIN")
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "purr".into());
        Ok(match self {
            Self::Mock => Arc::new(MockPurrClient::default()),
            Self::Cli if wsl => Arc::new(CliPurrClient::wsl(binary)),
            Self::Cli => Arc::new(CliPurrClient::new(binary)),
            Self::Http => Arc::new(HttpPurrClient::from_env()?),
        })
    }
}

/// Asynchronous feed of scheduler events and read failures.
pub type EventStream = Pin<Box<dyn Stream<Item = Result<JobEvent>> + Send>>;

/// The supplementary data needed to paint one inspector tab.
#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
pub enum DetailScope {
    /// Placement and scheduling explanation.
    #[default]
    Overview,
    /// Recent scheduler events for the job.
    Timeline,
    /// Recent job log lines.
    Logs,
}

/// Scheduler operations consumed by the desktop app and bar widget.
///
/// Clients may retain local state for a log follower, event cursor and the
/// most recent cancellation. A failed mutation can mean its receipt was lost.
/// The caller should refresh before retrying a submission or rerun.
#[async_trait]
pub trait PurrClient: Send + Sync {
    /// Read the queue and available history through a filter.
    ///
    /// # Errors
    ///
    /// Returns an error when the scheduler or its response is unavailable.
    async fn list_jobs(&self, filter: JobFilter) -> Result<Vec<JobRecord>>;
    /// Read detail for a scheduler job ID.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid or unavailable job ID or failed request.
    async fn get_job(&self, job_id: &str) -> Result<JobDetail>;
    /// Read the common job fields and supplementary data for one inspector tab.
    ///
    /// The default uses the full detail response. Adapters may omit fields
    /// used exclusively by other tabs.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid or unavailable job ID or failed request.
    async fn get_section(&self, job_id: &str, _scope: DetailScope) -> Result<JobDetail> {
        self.get_job(job_id).await
    }
    /// Read the job specification used to initialize an editable draft.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid or unavailable job ID or failed request.
    async fn get_spec(&self, job_id: &str) -> Result<JobSpec> {
        self.get_job(job_id).await.map(|detail| detail.spec)
    }
    /// Read placement and measured utilization for each reported GPU.
    ///
    /// # Errors
    ///
    /// Returns an error for unsupported telemetry or a failed request.
    async fn list_gpus(&self) -> Result<Vec<GpuSlot>>;
    /// Submit a job and read the accepted record.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid inputs, refused requests or missing receipts.
    async fn submit_job(&self, spec: JobSpec) -> Result<JobRecord>;
    /// Cancel the selected active job.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid or unavailable job ID or failed request.
    async fn cancel_job(&self, job_id: &str) -> Result<()>;
    /// Restore the last cancellation made through this client, if one is known.
    ///
    /// # Errors
    ///
    /// Returns an error if the scheduler refuses the undo or reports a failed request.
    async fn undo_last_cancel(&self) -> Result<Option<JobRecord>>;
    /// Ask the scheduler to replay a retained job specification.
    ///
    /// # Errors
    ///
    /// Returns an error for an unavailable or unsupported rerun or missing receipt.
    async fn rerun_job(&self, job_id: &str) -> Result<JobRecord>;
    /// Open the scheduler event stream.
    ///
    /// # Errors
    ///
    /// Returns an error if the stream could not be opened. Later failures are stream items.
    async fn stream_events(&self) -> Result<EventStream>;

    /// Read total effective CPU capacity when the backend exposes it.
    ///
    /// # Errors
    ///
    /// Returns an error if a supported capacity request fails.
    async fn total_cpus(&self) -> Result<Option<u32>> {
        Ok(None)
    }
}
