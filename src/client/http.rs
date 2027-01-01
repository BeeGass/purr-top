//! Read-only adapter for purr's Slurm REST gateway.
use std::env;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use async_trait::async_trait;
use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderValue};
use reqwest::{Certificate, Client, Identity, StatusCode, Url, redirect, tls};
use serde::Deserialize;
use serde_json::Value;

use super::cli::{check_id, parse_event, parse_record, spec_from_record};
use super::{EventStream, PurrClient};
use crate::model::{GpuSlot, JobDetail, JobEvent, JobFilter, JobRecord, JobSpec};

const API: &str = "slurm/v0.0.44";
const READ_ONLY: &str = "The HTTP adapter is read-only. Use --backend cli to manage jobs.";

/// Read-only client for a purr Slurm REST gateway over HTTPS.
pub struct HttpPurrClient {
    base: Url,
    client: Client,
    cursor: Arc<AtomicU64>,
}

#[derive(Default)]
struct Config {
    addr: String,
    ca: Option<PathBuf>,
    cert: Option<PathBuf>,
    key: Option<PathBuf>,
    jwt: Option<String>,
}

impl HttpPurrClient {
    /// Configure the endpoint and optional authentication from the environment.
    ///
    /// # Errors
    ///
    /// Returns an error when the endpoint, certificate configuration or
    /// authentication value is missing or invalid.
    pub fn from_env() -> Result<Self> {
        let path = |name: &str| env::var_os(name).map(PathBuf::from);
        Self::build(Config {
            addr: env::var("PURR_ADDR").context("Set PURR_ADDR to the purr REST endpoint.")?,
            ca: path("PURR_TLS_CA"),
            cert: path("PURR_TLS_CERT"),
            key: path("PURR_TLS_KEY"),
            jwt: env::var_os("SLURM_JWT")
                .map(|v| v.into_string().ok().context("Invalid SLURM_JWT"))
                .transpose()?,
        })
    }

    fn build(config: Config) -> Result<Self> {
        let addr = config.addr.trim();
        let scheme = if addr.contains("://") { "" } else { "https://" };
        let base = Url::parse(&format!("{scheme}{}/", addr.trim_end_matches('/')))
            .context("Invalid PURR_ADDR")?;
        ensure!(
            base.scheme() == "https"
                && base.host().is_some()
                && base.username().is_empty()
                && base.password().is_none()
                && base.query().is_none()
                && base.fragment().is_none(),
            "PURR_ADDR must be an HTTPS endpoint without credentials, query or fragment."
        );
        let mut headers = HeaderMap::new();
        if let Some(jwt) = config.jwt {
            ensure!(!jwt.trim().is_empty(), "Empty SLURM_JWT");
            let mut value =
                HeaderValue::from_str(&format!("Bearer {jwt}")).context("Invalid SLURM_JWT")?;
            value.set_sensitive(true);
            headers.insert(AUTHORIZATION, value);
        }
        let mut builder = Client::builder()
            .https_only(true)
            .min_tls_version(tls::Version::TLS_1_3)
            .redirect(redirect::Policy::none())
            .default_headers(headers)
            .connect_timeout(Duration::from_secs(5))
            .read_timeout(Duration::from_secs(40));
        if let Some(path) = config.ca {
            let roots =
                Certificate::from_pem_bundle(&fs::read(path).context("Cannot read PURR_TLS_CA")?)
                    .context("Invalid CA bundle in PURR_TLS_CA")?;
            ensure!(!roots.is_empty(), "No PEM certificates in PURR_TLS_CA");
            for root in roots {
                builder = builder.add_root_certificate(root);
            }
        }
        match (config.cert, config.key) {
            (Some(cert), Some(key)) => {
                let mut pem = fs::read(cert).context("Cannot read PURR_TLS_CERT")?;
                pem.push(b'\n');
                pem.extend(fs::read(key).context("Cannot read PURR_TLS_KEY")?);
                builder = builder
                    .identity(Identity::from_pem(&pem).context("Invalid client PEM identity")?);
            }
            (None, None) => {}
            _ => bail!("Set both PURR_TLS_CERT and PURR_TLS_KEY for mutual TLS."),
        }
        Ok(Self {
            base,
            client: builder.build()?,
            cursor: Arc::default(),
        })
    }

    async fn get(&self, path: &str) -> Result<Document> {
        let response = self
            .client
            .get(self.base.join(&format!("{API}/{path}"))?)
            .header(ACCEPT, "application/json")
            .timeout(Duration::from_secs(12))
            .send()
            .await?;
        let status = response.status();
        let document = response
            .json::<Document>()
            .await
            .with_context(|| format!("Purr REST returned {status} without a valid document"))?;
        document.checked(status)
    }
}

#[derive(Deserialize)]
struct Document {
    jobs: Option<Vec<Value>>,
    nodes: Option<Vec<Node>>,
    #[serde(default)]
    errors: Vec<ApiError>,
}

#[derive(Deserialize)]
struct Node {
    cpus: u32,
    effective_cpus: Option<u32>,
}

#[derive(Deserialize)]
struct ApiError {
    description: Option<String>,
    error: Option<String>,
}

impl Document {
    fn checked(self, status: StatusCode) -> Result<Self> {
        if let Some(e) = self.errors.first() {
            let reason = e
                .description
                .as_deref()
                .filter(|s| !s.is_empty())
                .or(e.error.as_deref())
                .unwrap_or("Unknown scheduler error");
            bail!("Purr REST ({status}) — {reason}");
        }
        ensure!(status.is_success(), "Purr REST returned {status}");
        Ok(self)
    }

    fn jobs(self) -> Result<Vec<Value>> {
        self.jobs.context("Missing jobs in purr REST response")
    }

    fn detail(self, id: &str) -> Result<JobDetail> {
        for row in self.jobs()? {
            let record = parse_record(&row)?;
            if record.id != id {
                continue;
            }
            let reason = ["state_description", "state_reason"]
                .iter()
                .filter_map(|k| row[k].as_str())
                .find(|s| !s.is_empty() && *s != "None");
            return Ok(JobDetail {
                spec: spec_from_record(&row, &record),
                record,
                why_summary: reason.map(|s| format!("Controller reported {s}.")),
                why_suggestions: vec!["Use --backend cli for purr why and live logs.".into()],
                log_tail: Vec::new(),
                events: Vec::new(),
            });
        }
        bail!("Job {id} missing from purr REST response")
    }
}

// Purr sends one JSON data line per SSE frame. Commit the reconnect cursor
// only after the frame is complete, including id-only heartbeat frames.
#[derive(Default)]
struct Frame {
    line: Vec<u8>,
    position: Option<u64>,
    event: Option<JobEvent>,
}

impl Frame {
    fn push(&mut self, byte: u8, cursor: &AtomicU64) -> Result<Option<JobEvent>> {
        if byte != b'\n' {
            ensure!(self.line.len() < 1024 * 1024, "Oversized REST event");
            self.line.push(byte);
            return Ok(None);
        }
        let line = std::str::from_utf8(&self.line)?.trim_end_matches('\r');
        let mut ready = None;
        if let Some(id) = line.strip_prefix("id:") {
            self.position = Some(id.trim().parse()?);
        } else if let Some(data) = line.strip_prefix("data:") {
            self.event = Some(parse_event(data)?);
        } else if line.is_empty() {
            if let Some(position) = self.position.take() {
                cursor.store(position, Ordering::Relaxed);
            }
            ready = self.event.take();
        }
        self.line.clear();
        Ok(ready)
    }
}

#[async_trait]
impl PurrClient for HttpPurrClient {
    async fn list_jobs(&self, filter: JobFilter) -> Result<Vec<JobRecord>> {
        let mut jobs = Vec::new();
        for row in self.get("jobs").await?.jobs()? {
            let job = parse_record(&row)?;
            if filter.matches(&job) {
                jobs.push(job);
            }
        }
        Ok(jobs)
    }

    async fn get_job(&self, job_id: &str) -> Result<JobDetail> {
        check_id(job_id)?;
        self.get(&format!("job/{job_id}")).await?.detail(job_id)
    }

    async fn total_cpus(&self) -> Result<Option<u32>> {
        let nodes = self
            .get("nodes")
            .await?
            .nodes
            .context("Missing nodes in purr REST response")?;
        let total = nodes.iter().try_fold(0u32, |total, n| {
            total
                .checked_add(n.effective_cpus.unwrap_or(n.cpus))
                .context("CPU count overflow")
        })?;
        Ok(Some(total))
    }

    async fn stream_events(&self) -> Result<EventStream> {
        let cursor = self.cursor.clone();
        let last = cursor.load(Ordering::Relaxed);
        let mut request = self
            .client
            .get(self.base.join("events")?)
            .header(ACCEPT, "text/event-stream");
        if last != 0 {
            request = request.header("last-event-id", last);
        }
        let mut response = request.send().await?.error_for_status()?;
        let content_type = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|s| s.to_str().ok());
        ensure!(
            content_type.is_some_and(|s| s.starts_with("text/event-stream")),
            "Expected purr REST event stream"
        );
        Ok(Box::pin(async_stream::try_stream! {
            let mut frame = Frame::default();
            while let Some(chunk) = response.chunk().await? {
                for byte in chunk {
                    if let Some(event) = frame.push(byte, &cursor)? {
                        yield event;
                    }
                }
            }
        }))
    }

    async fn list_gpus(&self) -> Result<Vec<GpuSlot>> {
        bail!("Per-card utilization is unavailable over HTTP. Use --backend cli for GPU details.")
    }

    async fn submit_job(&self, _spec: JobSpec) -> Result<JobRecord> {
        bail!(READ_ONLY)
    }

    async fn cancel_job(&self, _job_id: &str) -> Result<()> {
        bail!(READ_ONLY)
    }

    async fn undo_last_cancel(&self) -> Result<Option<JobRecord>> {
        bail!(READ_ONLY)
    }

    async fn rerun_job(&self, _job_id: &str) -> Result<JobRecord> {
        bail!(READ_ONLY)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::JobState;

    fn config(addr: &str) -> Config {
        Config {
            addr: addr.into(),
            ..Config::default()
        }
    }

    #[tokio::test]
    async fn endpoint_preserves_gateway_path_and_refuses_mutations() -> Result<()> {
        let client = HttpPurrClient::build(config("cluster.invalid:6820/gateway"))?;
        assert_eq!(
            client.base.join(&format!("{API}/jobs"))?.as_str(),
            "https://cluster.invalid:6820/gateway/slurm/v0.0.44/jobs"
        );
        assert!(client.get_job("../reconfigure").await.is_err());
        assert!(client.submit_job(JobSpec::default()).await.is_err());
        assert!(client.cancel_job("10").await.is_err());
        assert!(client.undo_last_cancel().await.is_err());
        assert!(client.rerun_job("10").await.is_err());
        Ok(())
    }

    #[test]
    fn reject_unsafe_addresses_and_incomplete_or_invalid_pem() -> Result<()> {
        for addr in [
            "",
            "http://cluster.invalid",
            "https://user@host",
            "host?token=x",
            "host#fragment",
        ] {
            assert!(HttpPurrClient::build(config(addr)).is_err());
        }
        let base = || config("https://cluster.invalid");
        let file = tempfile::NamedTempFile::new()?;
        fs::write(file.path(), b"not a certificate")?;
        let path = Some(file.path().to_owned());
        for invalid in [
            Config {
                ca: path.clone(),
                ..base()
            },
            Config {
                cert: path.clone(),
                ..base()
            },
            Config {
                key: path.clone(),
                ..base()
            },
            Config {
                cert: path.clone(),
                key: path,
                ..base()
            },
            Config {
                jwt: Some("bad\ntoken".into()),
                ..base()
            },
        ] {
            assert!(HttpPurrClient::build(invalid).is_err());
        }
        Ok(())
    }

    #[test]
    fn controller_job_units_and_application_errors() -> Result<()> {
        let reply: Document = serde_json::from_str(
            r#"{
            "jobs":[{"job_id":11, "name":"align", "job_state":["PENDING"],
            "state_reason":"Resources", "command":"align -v", "time_limit":{"number":45}}],
            "errors":[], "warnings":[]
        }"#,
        )?;
        let detail = reply.checked(StatusCode::OK)?.detail("11")?;
        assert_eq!(detail.record.state, JobState::Pending);
        assert_eq!(detail.record.time_limit_secs, 2700);
        assert_eq!(detail.spec.command, "align -v");
        assert!(detail.why_summary.unwrap().contains("Resources"));
        let failed: Document = serde_json::from_str(r#"{"errors":[{"description":"Refused"}]}"#)?;
        assert!(failed.checked(StatusCode::OK).is_err());
        let missing: Document = serde_json::from_str("{}")?;
        assert!(missing.jobs().is_err());
        Ok(())
    }

    #[test]
    fn sse_cursor_moves_only_at_the_end_of_a_frame() -> Result<()> {
        let mut frame = Frame::default();
        let cursor = AtomicU64::new(4);
        let bytes = b": nothing new\n\nid: 7\r\nevent: started\r\ndata: {\"event\":\"started\",\"time\":127.5,\"job_id\":8}\r\n";
        for &byte in bytes {
            assert!(frame.push(byte, &cursor)?.is_none());
        }
        assert_eq!(cursor.load(Ordering::Relaxed), 4);
        let event = frame.push(b'\n', &cursor)?.unwrap();
        assert_eq!(event.job_id, "8");
        assert_eq!(event.timestamp, 127);
        assert_eq!(cursor.load(Ordering::Relaxed), 7);
        for &byte in b"id: 12\n\n" {
            assert!(frame.push(byte, &cursor)?.is_none());
        }
        assert_eq!(cursor.load(Ordering::Relaxed), 12);
        Ok(())
    }
}
