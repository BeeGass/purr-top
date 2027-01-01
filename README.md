# purr-top

A native desktop queue and an independent status-bar widget for
[BeeGass/purr](https://github.com/BeeGass/purr). See which jobs are
running, why a job is waiting, and who is borrowing an idle GPU.

[Download purr-top](https://github.com/BeeGass/purr-top/releases/latest) · [Install the app or widget](docs/installation.md) · [Container image](https://github.com/BeeGass/purr-top/pkgs/container/purr-top) · [Changelog](CHANGELOG.md)

![The purr-top queue with running, pending and reclaimed jobs](.assets/spacious.svg)

## Try the queue

After installing the desktop, run the mock cluster. It simulates 24 jobs
on four nodes without executing any submitted command.

```sh
purr-top --backend mock
```

Press `/` to search, `j` or `k` to move, and **Enter** to inspect a job.
Select a pending job for its [scheduling explanation](.assets/overview.svg).
Press `g` to see [which jobs share a card](.assets/lending.svg).
The [compact layout](.assets/compact.svg) exposes the entire table.
The [settings gear](.assets/appearance.svg) lets you adjust density,
columns, shortcuts, monitoring and [appearance](.assets/paper.svg).

## Install either component

The [release page](https://github.com/BeeGass/purr-top/releases/latest)
has separate DEB, RPM, Arch, macOS and Windows downloads. The
[container](docs/installation.md#container) runs the read-only widget on
Linux amd64 and arm64. To build locally, use either row below.

| Component | From this checkout | Nix |
| --- | --- | --- |
| Desktop | `cargo install --locked --path . --bin purr-top` | `nix build .#default` |
| Widget | `cargo install --locked --path widget` | `nix build .#widget` |

The desktop runs on Linux (Wayland and X11), macOS and Windows.
The widget works independently of the desktop and its graphics stack.
See the [platform guide](docs/installation.md) for Ubuntu, NixOS,
macOS and Windows with a WSL scheduler.

## Check the queue from your bar

| GNOME with the desktop app | Standalone widget on a bottom bar |
| --- | --- |
| ![Hovering over the cat in Warm Graphite](.assets/widget.svg) | ![Warm Paper preview above a custom bottom bar](.assets/widget-paper.svg) |

The native Linux widget packages include the GNOME extension. Enable
**purr-top** in Extensions after signing back in. For a source build or
tar archive, run `bash gnome/install.sh --enable` from the extracted
directory. Hover over the sleeping cat to see live jobs. Click a job to
open its inspector if the desktop app is available.

The [widget guide](docs/widget.md) covers [Waybar](.assets/widget-waybar.svg),
[Polybar](examples/polybar/config.ini) and custom hosts that consume JSON
or text. Try the output in a terminal with
`purr-top-widget --backend mock --format tooltip --once`.

## Connect to purr

| Backend | Desktop command | Capabilities |
| --- | --- | --- |
| Mock | `purr-top --backend mock` | Local simulation including cancellation, undo and GPU reclamation |
| CLI | `purr-top --backend cli` | Live queue, history, logs, scheduling explanations, submission and job actions |
| HTTP | `purr-top --backend http` | Read-only REST preview using `PURR_ADDR` and optional client certificates |

The widget defaults to the local CLI, or HTTP if `PURR_ADDR` is set.
The desktop defaults to the demo when no backend is configured.
The separate `purr top` terminal command is unchanged.

## Performance and verification

The desktop keeps a sorted row index across compatible refreshes. The widget
selects five rows in one pass. See the [measurements](docs/performance.md),
[Lean proofs](proof/lean/README.md) and [TLA+ inspector model](proof/tla/README.md)
for the assumptions, executable checks and limits of those results.

[Desktop guide and shortcuts](docs/desktop.md) · [Design](DESIGN.md) ·
[API and verification](docs/API_AND_VERIFICATION.md) ·
[Contributing](CONTRIBUTING.md) · [Security](SECURITY.md)

## License

The code is [MIT licensed](LICENSE). The [font notices](assets/fonts/README.md)
and [guardrail license](scripts/guardrails/LICENSE) accompany their respective files.
