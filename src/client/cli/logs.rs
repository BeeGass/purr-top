//! One bounded log follower. Reading the entire log on every refresh would
//! grow both transfer cost and latency with a job's lifetime.

use std::{collections::VecDeque, process::Stdio, sync::Arc, time::Duration};

use anyhow::{Context, Result};
use tokio::{
    io::AsyncReadExt,
    process::Command,
    sync::{Mutex, Notify, watch},
    task::JoinHandle,
    time::{Instant, sleep, sleep_until},
};

const MAX_BYTES: usize = 64 * 1024;
const MAX_LINES: usize = 256;
// Leave room for two slow (10 s) inspector refreshes before retiring the reader.
const IDLE: Duration = Duration::from_secs(25);
const UNAVAILABLE: &[u8] = b"Log unavailable for this job.";

fn append_tail(buffer: &mut VecDeque<u8>, bytes: &[u8]) {
    let bytes = &bytes[bytes.len().saturating_sub(MAX_BYTES)..];
    let discard = (buffer.len() + bytes.len()).saturating_sub(MAX_BYTES);
    buffer.drain(..discard);
    buffer.extend(bytes);
}

fn mark_unavailable(buffer: &mut VecDeque<u8>) {
    if buffer.back().is_some_and(|byte| *byte != b'\n') {
        append_tail(buffer, b"\n");
    }
    append_tail(buffer, UNAVAILABLE);
}

pub(super) struct Follower {
    id: String,
    task: JoinHandle<()>,
    data: Arc<Mutex<VecDeque<u8>>>,
    last_poll: watch::Sender<Instant>,
    ready: Arc<Notify>,
}

impl Follower {
    pub(super) fn start(id: &str, mut command: Command) -> Result<Self> {
        let mut child = command
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut reader = child.stdout.take().context("No purr logs pipe")?;
        let data = Arc::new(Mutex::new(VecDeque::with_capacity(MAX_BYTES)));
        let buffer = data.clone();
        let (last_poll, heartbeat) = watch::channel(Instant::now());
        let ready = Arc::new(Notify::new());
        let notify = ready.clone();
        let task = tokio::spawn(async move {
            let mut chunk = [0; 8192];
            loop {
                let deadline = *heartbeat.borrow() + IDLE;
                let read = tokio::select! {
                    biased;
                    () = sleep_until(deadline) => {
                        if heartbeat.borrow().elapsed() >= IDLE {
                            break;
                        }
                        continue;
                    }
                    read = reader.read(&mut chunk) => read,
                };
                let size = match read {
                    Ok(0) => {
                        if !child.wait().await.is_ok_and(|status| status.success()) {
                            mark_unavailable(&mut *buffer.lock().await);
                        }
                        notify.notify_one();
                        break;
                    }
                    Ok(n) => n,
                    Err(_) => {
                        mark_unavailable(&mut *buffer.lock().await);
                        notify.notify_one();
                        break;
                    }
                };
                append_tail(&mut *buffer.lock().await, &chunk[..size]);
                notify.notify_one();
            }
        });
        Ok(Self {
            id: id.to_owned(),
            task,
            data,
            ready,
            last_poll,
        })
    }

    pub(super) fn needs_restart(&self, id: &str, active: bool) -> bool {
        self.id != id
            || (self.task.is_finished() && (active || self.last_poll.borrow().elapsed() >= IDLE))
    }

    pub(super) async fn snapshot(&self) -> Vec<String> {
        self.last_poll.send_replace(Instant::now());
        if !self.task.is_finished() && self.data.lock().await.is_empty() {
            tokio::select! {
                () = self.ready.notified() => {},
                () = sleep(Duration::from_millis(150)) => {},
            }
        }
        let mut bytes = self.data.lock().await;
        let text = String::from_utf8_lossy(bytes.make_contiguous());
        let mut lines: Vec<_> = text
            .lines()
            .rev()
            .take(MAX_LINES)
            .map(str::to_owned)
            .collect();
        lines.reverse();
        lines
    }
}

impl Drop for Follower {
    fn drop(&mut self) {
        // Child::kill_on_drop also reaps the process when the task is aborted.
        self.task.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_cap_includes_failure_messages_and_overlong_chunks() {
        let mut buffer = VecDeque::with_capacity(MAX_BYTES);
        let block = vec![b'x'; MAX_BYTES + 1];
        append_tail(&mut buffer, &block);
        assert_eq!(buffer.len(), MAX_BYTES);
        mark_unavailable(&mut buffer);
        let view = buffer.make_contiguous();
        assert_eq!(view.len(), MAX_BYTES);
        assert!(view.ends_with(b"\nLog unavailable for this job."));
    }
}
