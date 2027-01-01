mod app;
mod backend;
mod inspector;
mod ui;

use std::env;

use anyhow::{Result, anyhow, bail, ensure};
use purr_top::{
    client::Mode,
    templates::{Settings, Store},
};

struct Options {
    mode: Mode,
    wsl: bool,
    inspect: Option<String>,
}

const HELP: &str = "\
purr-top [--backend mock|cli|http] [--wsl] [--inspect ID]

--inspect ID  Open a job in the inspector.

PURR_BIN selects CLI, PURR_ADDR selects read-only HTTP. Without configuration the demo runs locally.
TLS options: PURR_TLS_CA, PURR_TLS_CERT, PURR_TLS_KEY. Use SLURM_JWT for bearer authentication.
";

fn options(
    args: impl IntoIterator<Item = String>,
    configured: impl Fn(&str) -> bool,
) -> Result<Option<Options>> {
    let mut args = args.into_iter();
    let mut mode = None;
    let mut wsl = false;
    let mut inspect = None;
    while let Some(arg) = args.next() {
        let (flag, inline) = arg
            .split_once('=')
            .map_or((arg.as_str(), None), |(flag, value)| (flag, Some(value)));
        let mut value = || {
            inline
                .map(str::to_owned)
                .or_else(|| args.next())
                .filter(|value| !value.trim().is_empty() && !value.starts_with('-'))
                .ok_or_else(|| anyhow!("{flag} needs a value"))
        };
        match flag {
            "-h" | "--help" if inline.is_none() => return Ok(None),
            "--wsl" if inline.is_none() => wsl = true,
            "--inspect" => inspect = Some(value()?),
            "--backend" => mode = Some(value()?),
            _ => bail!("Unknown option {arg}. Run purr-top --help."),
        }
    }
    let mode = match mode.as_deref() {
        Some(s) => Mode::parse(s)?,
        None if wsl => Mode::Cli,
        None if configured("PURR_ADDR") => Mode::Http,
        None if configured("PURR_BIN") || configured("PURR_RUN_DIR") => Mode::Cli,
        None => Mode::Mock,
    };
    ensure!(!wsl || mode == Mode::Cli, "--wsl requires the CLI backend");
    Ok(Some(Options { mode, wsl, inspect }))
}

fn main() -> Result<()> {
    let args = env::args_os()
        .skip(1)
        .map(|arg| {
            arg.into_string()
                .map_err(|_| anyhow!("Options must be valid Unicode"))
        })
        .collect::<Result<Vec<_>>>()?;
    let configured = |key: &str| env::var_os(key).is_some_and(|s| !s.is_empty());
    let Some(Options { mode, wsl, inspect }) = options(args, configured)? else {
        print!("{HELP}");
        return Ok(());
    };
    let client = mode.client(wsl)?;
    // Load geometry before creating the native window. No file reads in the paint loop.
    let mut warnings = Vec::new();
    let store = Store::discover()
        .map_err(|e| warnings.push(e.to_string()))
        .ok();
    let settings = store
        .as_ref()
        .and_then(|s| {
            s.load_settings()
                .map_err(|e| warnings.push(e.to_string()))
                .ok()
        })
        .unwrap_or_default();
    let templates = store
        .as_ref()
        .and_then(|s| {
            s.load_templates()
                .map_err(|e| warnings.push(e.to_string()))
                .ok()
        })
        .unwrap_or_default();
    let mut viewport = egui::ViewportBuilder::default()
        .with_app_id("purr-top")
        .with_icon(eframe::icon_data::from_png_bytes(include_bytes!(
            "../assets/purr-top.png"
        ))?)
        .with_inner_size(settings.size)
        .with_min_inner_size(Settings::MIN_SIZE)
        .with_maximized(settings.maximized);
    if let Some(pos) = settings.position {
        viewport = viewport.with_position(pos);
    }
    #[cfg(target_os = "macos")]
    let viewport = viewport
        .with_titlebar_shown(false)
        .with_fullsize_content_view(true);
    let native = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    eframe::run_native(
        "purr-top",
        native,
        Box::new(move |cc| {
            let backend =
                backend::Backend::start(cc.egui_ctx.clone(), client, store, &settings, mode)?;
            let mut app = app::App::new(&cc.egui_ctx, mode, backend, settings, templates, warnings);
            app.inspect_on_arrival = inspect;
            Ok(Box::new(app))
        }),
    )
    .map_err(|e| anyhow!("{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_select_backend_and_require_a_job_id_for_inspect() -> Result<()> {
        fn parse(flags: &[&str], keys: &[&str]) -> Result<Option<Options>> {
            options(flags.iter().map(|flag| (*flag).to_owned()), |key| {
                keys.contains(&key)
            })
        }

        assert_eq!(parse(&[], &[])?.unwrap().mode, Mode::Mock);
        assert_eq!(parse(&[], &["PURR_BIN"])?.unwrap().mode, Mode::Cli);
        assert_eq!(parse(&[], &["PURR_ADDR"])?.unwrap().mode, Mode::Http);
        assert_eq!(parse(&["--wsl"], &["PURR_ADDR"])?.unwrap().mode, Mode::Cli);
        let explicit = parse(&["--backend=mock", "--inspect=48223_1"], &["PURR_BIN"])?;
        let explicit = explicit.unwrap();
        assert_eq!(explicit.mode, Mode::Mock);
        assert_eq!(explicit.inspect.as_deref(), Some("48223_1"));
        assert!(parse(&["--inspect", "--wsl"], &[]).is_err());
        assert!(parse(&["--inspect", "   "], &[]).is_err());
        assert!(parse(&["--backend", "http", "--wsl"], &[]).is_err());
        assert!(parse(&["--help"], &[])?.is_none());
        Ok(())
    }
}
