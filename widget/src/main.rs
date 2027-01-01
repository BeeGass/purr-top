use std::{env, io::ErrorKind, time::Duration};

use anyhow::{Result, bail, ensure};
use purr_top::{
    client::{Mode, PurrClient},
    model::JobState,
    monitor::{Feed, Reader, next_delay},
    panel::{Frame, frame},
    templates::{Settings, Store},
};
use serde_json::json;
use tokio::io::AsyncWriteExt;
use unicode_width::UnicodeWidthStr;

const VERSION: &str = concat!(env!("CARGO_PKG_NAME"), " ", env!("CARGO_PKG_VERSION"), "\n");
const HELP: &str = "\
purr-top-widget [--backend mock|cli|http] [--wsl] [--format FORMAT] [--once] [--interval SECS]

Read the purr queue for a desktop bar or custom widget.

  --format json      Newline-delimited queue frames (default)
  --format waybar    Newline-delimited Waybar custom-module objects
  --format text      One compact line per update
  --format tooltip   Plain multiline queue preview
  --once             Print one update and exit
  --interval SECS    Delay between updates, 1–3600 (defaults to the saved refresh interval)
  --backend MODE     CLI by default, HTTP if PURR_ADDR is set, or mock for sample jobs
  --wsl              Use the purr CLI inside WSL
  -h, --help         Show this help
  -V, --version      Show the installed version

PURR_BIN selects the CLI executable. HTTP uses PURR_ADDR and the same
TLS and bearer authentication settings as purr-top.
";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Format {
    #[default]
    Json,
    Waybar,
    Text,
    Tooltip,
}

struct Options {
    mode: Mode,
    wsl: bool,
    format: Format,
    once: bool,
    interval: Option<Duration>,
}

enum Invocation {
    Run(Options),
    Print(&'static str),
}

fn options(args: impl IntoIterator<Item = String>, has_http_address: bool) -> Result<Invocation> {
    let mut args = args.into_iter();
    let (mut mode, mut wsl) = (None, false);
    let (mut format, mut once, mut interval) = (Format::default(), false, None);
    while let Some(arg) = args.next() {
        let (flag, inline) = arg
            .split_once('=')
            .map_or((arg.as_str(), None), |(k, v)| (k, Some(v)));
        let mut value = || {
            inline
                .map(str::to_owned)
                .or_else(|| args.next())
                .filter(|v| !v.trim().is_empty() && !v.starts_with('-'))
                .ok_or_else(|| anyhow::anyhow!("{flag} needs a value"))
        };
        match flag {
            "-h" | "--help" if inline.is_none() => return Ok(Invocation::Print(HELP)),
            "-V" | "--version" if inline.is_none() => return Ok(Invocation::Print(VERSION)),
            "--once" if inline.is_none() => once = true,
            "--wsl" if inline.is_none() => wsl = true,
            "--backend" => mode = Some(Mode::parse(&value()?)?),
            "--format" => {
                format = match value()?.as_str() {
                    "json" => Format::Json,
                    "waybar" => Format::Waybar,
                    "text" => Format::Text,
                    "tooltip" => Format::Tooltip,
                    unknown => {
                        bail!("Unknown format {unknown}. Choose json, waybar, text or tooltip.")
                    }
                };
            }
            "--interval" => {
                let seconds = value()?
                    .parse::<u64>()
                    .ok()
                    .filter(|s| (1..=3600).contains(s));
                interval = Some(Duration::from_secs(seconds.ok_or_else(|| {
                    anyhow::anyhow!("Use 1 to 3600 whole seconds for --interval")
                })?));
            }
            _ => bail!("Unknown option {arg}. Run purr-top-widget --help."),
        }
    }
    let mode = mode.unwrap_or(if has_http_address && !wsl {
        Mode::Http
    } else {
        Mode::Cli
    });
    ensure!(
        !wsl || matches!(mode, Mode::Cli),
        "--wsl requires the CLI backend"
    );
    Ok(Invocation::Run(Options {
        mode,
        wsl,
        format,
        once,
        interval,
    }))
}

fn status_text(mode: Mode, offline: bool, counts: Option<(usize, usize)>) -> String {
    let mut parts = Vec::with_capacity(3);
    if matches!(mode, Mode::Mock) {
        parts.push("Mock".to_owned());
    }
    if offline {
        parts.push("Offline".to_owned());
    }
    if let Some((running, pending)) = counts {
        parts.push(format!("{running} running · {pending} pending"));
    } else if !offline {
        parts.push("Connecting".to_owned());
    }
    parts.join(" · ")
}

fn clock(secs: u64) -> String {
    format!("{:02}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
}

fn column(value: &str, width: usize) -> String {
    let mut text = value.to_owned();
    if text.width() > width {
        while text.width() >= width {
            text.pop();
        }
        text.push('…');
    }
    text.push_str(&" ".repeat(width.saturating_sub(text.width())));
    text
}

fn tooltip(view: &Frame, markup: bool) -> String {
    let title = if markup {
        format!("<b>purr-top</b>   ·   {}", escape_markup(view.backend))
    } else {
        format!("purr-top · {}", view.backend)
    };
    let mut lines = vec![title];
    if view.offline {
        lines.push(if view.summary.is_some() {
            "Offline · Last known queue".into()
        } else {
            "Offline · No queue data".into()
        });
    }
    let Some(s) = &view.summary else {
        if !view.offline {
            lines.push("Connecting…".into());
        }
        return lines.join("\n");
    };
    let guests = if s.guests > 0 {
        format!(
            " ({} guest{})",
            s.guests,
            if s.guests == 1 { "" } else { "s" }
        )
    } else {
        String::new()
    };
    lines.push(format!(
        "{} running{guests} · {} pending",
        s.running, s.pending
    ));
    let total_cpus = s
        .total_cpus
        .map_or_else(|| "—".into(), |total| total.to_string());
    let gpus = s.allocated_gpus.zip(s.total_gpus).map_or_else(
        || "—".into(),
        |(allocated, total)| format!("{allocated}/{total}"),
    );
    lines.push(format!("CPUs {}/{} · GPUs {gpus}", s.cpus, total_cpus));
    if s.jobs.is_empty() {
        lines.push("No running or pending jobs".into());
    }
    let id_width = s
        .jobs
        .iter()
        .map(|j| j.id.width())
        .max()
        .unwrap_or(0)
        .clamp(5, 12);
    let name_width = s
        .jobs
        .iter()
        .map(|j| j.name.width())
        .max()
        .unwrap_or(0)
        .clamp(12, 20);
    if !s.jobs.is_empty() {
        lines.push(String::new());
    }
    for job in &s.jobs {
        let name = if job.name.trim().is_empty() {
            "Unnamed job"
        } else {
            &job.name
        };
        let elapsed = if job.status == "Pending" && job.elapsed == 0 {
            "—".into()
        } else {
            clock(job.elapsed)
        };
        let limit = if job.limit == 0 {
            "—".into()
        } else {
            clock(job.limit)
        };
        let row = format!(
            "#{}  {}  {:7}  {elapsed:>8} / {limit}",
            column(&job.id, id_width),
            column(name, name_width),
            job.status,
        );
        lines.push(if markup {
            format!("<tt>{}</tt>", escape_markup(&row))
        } else {
            row
        });
    }
    lines.join("\n")
}

fn escape_markup(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len().min(512));
    for ch in text.chars() {
        match ch {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            literal => escaped.push(literal),
        }
    }
    escaped
}

fn render(format: Format, mode: Mode, view: &Frame) -> Result<String> {
    let text = || {
        status_text(
            mode,
            view.offline,
            view.summary.as_ref().map(|s| (s.running, s.pending)),
        )
    };
    Ok(match format {
        Format::Json => serde_json::to_string(view)?,
        Format::Text => text(),
        Format::Tooltip => tooltip(view, false),
        Format::Waybar => {
            let class = if view.offline {
                "offline"
            } else if matches!(mode, Mode::Mock) {
                "mock"
            } else {
                match &view.summary {
                    Some(s) if s.pending > 0 => "pending",
                    Some(s) if s.running > 0 => "running",
                    Some(_) => "idle",
                    None => "connecting",
                }
            };
            serde_json::to_string(&json!({
                "text": escape_markup(&text()),
                "tooltip": tooltip(view, true),
                "class": class,
            }))?
        }
    })
}

async fn read_counts(
    reader: &Reader,
    client: &dyn PurrClient,
    counts: &mut Option<(usize, usize)>,
) -> bool {
    let Ok(jobs) = reader.read_queue(client).await else {
        return true;
    };
    let (mut running, mut pending) = (0, 0);
    for job in jobs {
        running += usize::from(job.state == JobState::Running);
        pending += usize::from(job.state == JobState::Pending);
    }
    *counts = Some((running, pending));
    false
}

fn stream(opts: Options, client: &dyn PurrClient, settings: &Settings) -> Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let result = runtime.block_on(async {
        let interval = opts
            .interval
            .unwrap_or_else(|| Duration::from_secs(settings.intervals().0));
        let mut feed = Feed::default();
        let mut reader = Reader::live();
        let mut stdout = tokio::io::stdout();
        let mut counts = None;
        let mut failures = 0;
        let run = async {
            loop {
                let (mut output, offline) = if opts.format == Format::Text {
                    let offline = read_counts(&reader, client, &mut counts).await;
                    (status_text(opts.mode, offline, counts), offline)
                } else {
                    feed.update(reader.read(client).await);
                    let view = frame(opts.mode, settings, &feed);
                    (render(opts.format, opts.mode, &view)?, view.offline)
                };
                output.push('\n');
                if opts.format == Format::Tooltip && !opts.once {
                    output.push('\n');
                }
                let write = async {
                    stdout.write_all(output.as_bytes()).await?;
                    stdout.flush().await
                };
                match write.await {
                    Err(err) if err.kind() == ErrorKind::BrokenPipe => return Ok(()),
                    Err(err) => return Err(err.into()),
                    Ok(()) if opts.once => return Ok(()),
                    Ok(()) => {
                        tokio::time::sleep(next_delay(interval, offline, &mut failures)).await
                    }
                }
            }
        };
        #[cfg(unix)]
        {
            use tokio::signal::unix::{SignalKind, signal};
            let mut stop = signal(SignalKind::terminate())?;
            tokio::select! {
                result = run => result,
                _ = stop.recv() => Ok(()),
                result = tokio::signal::ctrl_c() => result.map_err(Into::into),
            }
        }
        #[cfg(not(unix))]
        tokio::select! {
            result = run => result,
            result = tokio::signal::ctrl_c() => result.map_err(Into::into),
        }
    });
    // A bar may stop reading without closing its pipe before sending SIGTERM.
    runtime.shutdown_background();
    result
}

fn main() -> Result<()> {
    let address = env::var_os("PURR_ADDR").is_some_and(|s| !s.is_empty());
    let args = env::args_os()
        .skip(1)
        .map(|arg| {
            arg.into_string()
                .map_err(|_| anyhow::anyhow!("Options must be valid Unicode"))
        })
        .collect::<Result<Vec<_>>>()?;
    let opts = match options(args, address)? {
        Invocation::Run(options) => options,
        Invocation::Print(text) => {
            print!("{text}");
            return Ok(());
        }
    };
    let client = opts.mode.client(opts.wsl)?;
    let settings = Store::discover()
        .and_then(|store| store.load_settings())
        .unwrap_or_else(|error| {
            eprintln!("Could not load purr-top settings. Using defaults. {error:#}");
            Settings::default()
        });
    stream(opts, client.as_ref(), &settings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use purr_top::panel::{Job, Summary};
    use serde_json::{Value, from_str};

    fn sample() -> Frame {
        Frame {
            backend: "Mock cluster",
            light: None,
            accent: ["#e09f3e".into(), "#b97714".into()],
            offline: false,
            summary: Some(Summary {
                running: 1,
                pending: 2,
                guests: 1,
                cpus: 8,
                total_cpus: Some(32),
                total_gpus: Some(8),
                allocated_gpus: Some(2),
                cards: Vec::new(),
                jobs: vec![Job {
                    id: "19_42".into(),
                    name: "a <b> & \"β\"'".into(),
                    status: "Guest",
                    elapsed: 133,
                    limit: 3600,
                }],
            }),
        }
    }

    fn parse(flags: &[&str], address: bool) -> Result<Invocation> {
        options(flags.iter().copied().map(str::to_owned), address)
    }

    fn run(flags: &[&str], address: bool) -> Result<Options> {
        match parse(flags, address)? {
            Invocation::Run(options) => Ok(options),
            Invocation::Print(_) => bail!("Expected widget options"),
        }
    }

    #[test]
    fn options_cover_help_output_formats_backends_and_polling() -> Result<()> {
        assert!(matches!(
            parse(&["--help"], false)?,
            Invocation::Print(HELP)
        ));
        assert!(HELP.contains("--format waybar"));
        assert!(matches!(run(&[], false)?.mode, Mode::Cli));
        assert!(matches!(run(&[], true)?.mode, Mode::Http));
        assert!(matches!(run(&["--wsl"], true)?.mode, Mode::Cli));
        let opts = run(
            &[
                "--backend=mock",
                "--format",
                "tooltip",
                "--once",
                "--interval=5",
            ],
            true,
        )?;
        assert!(matches!(opts.mode, Mode::Mock));
        assert_eq!(opts.format, Format::Tooltip);
        assert!(opts.once);
        assert_eq!(opts.interval, Some(Duration::from_secs(5)));
        for invalid in [
            &["--interval", "0"][..],
            &["--interval", "3601"],
            &["--format", "csv"],
            &["--format"],
            &["--format", "--once"],
            &["--backend", "http", "--wsl"],
            &["--version=1"],
        ] {
            assert!(parse(invalid, false).is_err(), "{invalid:?}");
        }
        Ok(())
    }

    #[test]
    fn waybar_has_pango_safe_tooltip_and_labels_mock_explicitly() -> Result<()> {
        let view = sample();
        let output = render(Format::Waybar, Mode::Mock, &view)?;
        assert_eq!(output.lines().count(), 1);
        let output: Value = from_str(&output)?;
        assert_eq!(output["class"], "mock");
        assert_eq!(output["text"], "Mock · 1 running · 2 pending");
        let tip = output["tooltip"].as_str().unwrap();
        assert!(tip.contains("1 running (1 guest) · 2 pending"));
        assert!(tip.contains("CPUs 8/32 · GPUs 2/8"));
        assert!(tip.contains("#19_42  a &lt;b&gt; &amp; &quot;β&quot;&apos;"));
        assert!(tip.contains("00:02:13 / 01:00:00"));
        assert_eq!(column("長い名前の例", 7), "長い名…");
        assert_eq!(column("λ値", 5), "λ値  ");
        let plain = render(Format::Tooltip, Mode::Mock, &view)?;
        assert!(plain.contains("a <b> & \"β\"'"));
        Ok(())
    }

    #[test]
    fn offline_output_preserves_explicitly_labeled_stale_counts() -> Result<()> {
        let mut view = sample();
        view.offline = true;
        let output: Value = from_str(&render(Format::Waybar, Mode::Mock, &view)?)?;
        assert_eq!(output["class"], "offline");
        assert_eq!(output["text"], "Mock · Offline · 1 running · 2 pending");
        assert!(
            output["tooltip"]
                .as_str()
                .unwrap()
                .contains("Last known queue")
        );
        let raw: Value = from_str(&render(Format::Json, Mode::Mock, &view)?)?;
        assert_eq!(raw["offline"], true);
        assert_eq!(raw["summary"]["running"], 1);

        view.summary = None;
        assert_eq!(render(Format::Text, Mode::Cli, &view)?, "Offline");
        assert!(render(Format::Tooltip, Mode::Mock, &view)?.contains("Offline · No queue data"));
        Ok(())
    }

    #[test]
    fn stream_backoff_is_bounded_and_recovery_restores_the_interval() {
        let mut failures = 0;
        let every_second = Duration::from_secs(1);
        for expected in [2, 4, 8, 16, 16] {
            let delay = next_delay(every_second, true, &mut failures);
            assert_eq!(delay, Duration::from_secs(expected));
        }
        assert_eq!(next_delay(every_second, false, &mut failures), every_second);
        let slower = Duration::from_secs(30);
        assert_eq!(next_delay(slower, true, &mut failures), slower);
        assert_eq!(failures, 1);
    }
}
