# Changelog

## 0.1.0

The first public release includes two independently installable programs.

- **purr-top** provides a keyboard-driven job table, GPU lending view,
  scheduling explanations, log tails, submission templates, reruns and
  cancellation with undo. The command-line adapter supports a local purr
  client or Windows with WSL. HTTP monitoring is read-only.
- **purr-top-widget** provides a GNOME Shell preview and text, tooltip,
  JSON and Waybar output for custom bars. The headless container includes
  this program and starts with a single mock preview.
- Both programs support `--version` and `--backend mock`. The
  [installation guide](docs/installation.md) covers supported platforms
  and the [widget guide](docs/widget.md) covers desktop integration.

This is a separate client release. It leaves the scheduler, its state and
the `purr top` terminal command unchanged.
