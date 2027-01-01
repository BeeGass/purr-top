//! The desktop reports its packaged version before client or window startup.
#![cfg(feature = "desktop")]

use std::process::Command;

#[test]
fn version_exits_before_starting_the_desktop() -> anyhow::Result<()> {
    for flag in ["--version", "-V"] {
        let output = Command::new(env!("CARGO_BIN_EXE_purr-top"))
            .env("PURR_ADDR", "http://invalid.example")
            .args(["--backend=http", flag])
            .output()?;
        assert!(output.status.success(), "{output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
        assert_eq!(
            output.stdout,
            concat!("purr-top ", env!("CARGO_PKG_VERSION"), "\n").as_bytes()
        );
    }
    Ok(())
}
