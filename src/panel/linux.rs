use super::frame;
use crate::{client::Mode, monitor::Feed, templates::Settings};
use anyhow::Result;
use std::time::Duration;
use std::{
    env, fs,
    io::ErrorKind,
    os::unix::fs::{FileTypeExt, MetadataExt},
    path::PathBuf,
};
use tokio::io::AsyncWriteExt;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, BufReader},
    net::{UnixListener, UnixStream},
    sync::watch,
    time::timeout,
};

struct Socket(PathBuf);
impl Drop for Socket {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_file(&self.0)
            && error.kind() != ErrorKind::NotFound
        {
            eprintln!("Could not remove the desktop preview socket. {error}");
        }
    }
}

fn bind(dir: PathBuf) -> Result<(Socket, UnixListener)> {
    let info = fs::metadata(&dir)?;
    anyhow::ensure!(
        dir.is_absolute()
            && info.uid() == fs::metadata("/proc/self")?.uid()
            && info.mode() & 0o077 == 0,
        "Expected a private runtime directory"
    );
    let path = dir.join(format!("purr-top-{}.sock", std::process::id()));
    // A PID can be reused after an unclean exit. Never replace a regular file.
    if fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_socket()) {
        fs::remove_file(&path)?;
    }
    let listener = UnixListener::bind(&path)?;
    Ok((Socket(path), listener))
}

/// Serve the desktop's queue preview on its per-process Unix socket.
///
/// The socket lives under the user's private runtime directory. The callback
/// receives a job ID only when it matches the last published snapshot.
pub async fn listen(
    mode: Mode,
    feed: watch::Receiver<Feed>,
    settings: watch::Receiver<Settings>,
    inspect: impl Fn(String),
) {
    let Some(dir) = env::var_os("XDG_RUNTIME_DIR") else {
        return;
    };
    let (_socket, listener) = match bind(dir.into()) {
        Ok(pair) => pair,
        Err(e) => {
            eprintln!("Desktop preview unavailable. {e}");
            return;
        }
    };
    // One panel per desktop. A fresh hover replaces any stale connection.
    let Ok((mut stream, _)) = listener.accept().await else {
        return;
    };
    loop {
        tokio::select! {
            peer = listener.accept() => {
                let Ok((next, _)) = peer else { break };
                stream = next;
            }
            result = serve(stream, mode, feed.clone(), settings.clone()) => {
                if let Ok(Some(id)) = result {
                    inspect(id);
                }
                let Ok((next, _)) = listener.accept().await else { break };
                stream = next;
            }
        }
    }
}

async fn serve(
    stream: UnixStream,
    mode: Mode,
    mut feed: watch::Receiver<Feed>,
    mut settings: watch::Receiver<Settings>,
) -> Result<Option<String>> {
    let (input, mut output) = stream.into_split();
    let mut input = BufReader::new(input.take(256));
    let mut selection = Vec::new();
    loop {
        let current = feed.borrow_and_update().clone();
        let preferences = settings.borrow_and_update().clone();
        let mut bytes = serde_json::to_vec(&frame(mode, &preferences, &current))?;
        bytes.push(b'\n');
        timeout(Duration::from_secs(2), output.write_all(&bytes)).await??;
        tokio::select! {
            read = input.read_until(b'\n', &mut selection) => {
                read?;
                return Ok(std::str::from_utf8(&selection)?.strip_suffix('\n')
                    .filter(|id| current.snapshot.jobs.iter().any(|job| job.id == *id))
                    .map(str::to_owned));
            }
            changed = feed.changed() => if changed.is_err() { break; },
            changed = settings.changed() => if changed.is_err() { break; },
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{client::MockPurrClient, monitor::Reader};
    use serde_json::Value;

    #[tokio::test]
    async fn socket_follows_app_state_and_accepts_only_known_ids() -> Result<()> {
        let temp = tempfile::tempdir()?;
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(temp.path(), fs::Permissions::from_mode(0o700))?;
        let (path, listener) = bind(temp.path().to_owned())?;
        let mock = MockPurrClient::default();
        let mut current = Feed::default();
        current.update(Reader::default().read(&mock).await);
        let (tx, rx) = watch::channel(current);
        let (prefs, settings) = watch::channel(Settings::default());
        for valid in [true, false] {
            let peer = UnixStream::connect(&path.0).await?;
            let (socket, _) = listener.accept().await?;
            let task = tokio::spawn(serve(socket, Mode::Mock, rx.clone(), settings.clone()));
            let (input, mut output) = peer.into_split();
            let mut lines = BufReader::new(input).lines();
            let frame: Value = serde_json::from_str(&lines.next_line().await?.unwrap())?;
            assert_eq!(frame["backend"], "Mock cluster");
            let id = frame["summary"]["jobs"][0]["id"].as_str().unwrap();
            if valid {
                prefs.send_modify(|s| s.light = true);
                let paper: Value = serde_json::from_str(&lines.next_line().await?.unwrap())?;
                assert_eq!(paper["light"], true);
                tx.send_modify(|f| f.update(Err(anyhow::anyhow!("private error details"))));
                let line = lines.next_line().await?.unwrap();
                assert!(!line.contains("private error details"));
                let offline: Value = serde_json::from_str(&line)?;
                assert_eq!(offline["offline"], true);
                assert_eq!(frame["summary"], offline["summary"]);
            }
            let request = if valid { id } else { "cancel 123" };
            output.write_all(format!("{request}\n").as_bytes()).await?;
            assert_eq!(task.await??.as_deref(), valid.then_some(id));
        }
        let socket = path.0.clone();
        drop(path);
        assert!(!socket.exists());
        Ok(())
    }
}
