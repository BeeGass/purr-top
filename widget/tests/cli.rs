//! Exercises the standalone text stream against a local fixture.
#![cfg(unix)]

use std::{
    fs,
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::PathBuf,
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::Result;

struct TestDirectory(PathBuf);

impl Drop for TestDirectory {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0) {
            eprintln!("Could not remove the widget test directory. {error}");
        }
    }
}

#[test]
fn plain_text_reads_only_the_queue() -> Result<()> {
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let path = std::env::temp_dir().join(format!("purr-widget-{}-{nonce}", std::process::id()));
    fs::DirBuilder::new().mode(0o700).create(&path)?;
    let directory = TestDirectory(path);
    let scheduler = directory.0.join("purr");
    let script = r#"#!/bin/sh
set -eu
printf '%s\n' "$*" >> "$0.calls"
if [ "$*" != 'queue --json' ]; then
    exit 1
fi
printf '%s\n' '{"jobs":[{"job_id":11,"job_state":["RUNNING"]},{"job_id":12,"job_state":["PENDING"]}]}'
"#;
    fs::write(&scheduler, script)?;
    fs::set_permissions(&scheduler, fs::Permissions::from_mode(0o700))?;
    let output = Command::new(env!("CARGO_BIN_EXE_purr-top-widget"))
        .env("PURR_BIN", &scheduler)
        .env("XDG_CONFIG_HOME", directory.0.join("config"))
        .args(["--backend", "cli", "--format", "text", "--once"])
        .output()?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8(output.stdout)?, "1 running · 1 pending\n");
    assert_eq!(
        fs::read_to_string(scheduler.with_extension("calls"))?,
        "queue --json\n"
    );
    Ok(())
}
