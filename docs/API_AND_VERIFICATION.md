# API and verification

The binary in `src/main.rs` starts eframe with wgpu. `src/backend.rs` owns
the Tokio runtime, event subscriptions and bounded queues. `src/app.rs`
handles input and selection. `src/ui/table.rs` draws visible rows using
`egui_extras::TableBuilder`. The [client contract](../src/client/mod.rs),
[model](../src/model.rs) and [storage](../src/templates.rs) can be tested separately.
Inter and JetBrains Mono ship under the [SIL Open Font License](../assets/fonts/OFL.txt).

```sh
cargo fmt --all -- --check
cargo test --workspace --locked
cargo clippy --workspace --locked --all-targets --all-features -- -D warnings
```

On a host managed by purr, run checks in a bounded allocation, for example `purr run --cpus 6 --mem 9G --time 15m --shards 1 -- cargo test --locked`.

The [verification script](../scripts/verify_fast.sh) separates source checks
(`--stage 0`), the Rust matrix (`--stage 1`) and release builds
(`--stage 2`). Use `--stage all` to run the three together.
For the source checks install Python 3.11 or newer with PyYAML, Node.js and Git.
On Ubuntu, `sudo apt install python3-yaml nodejs shellcheck` supplies the
additional tools. Set `ACTIONLINT` to the path of the actionlint binary or
put it on `PATH` for workflow linting. CI requires a checksum-verified copy.
The Nix development shell includes actionlint, ShellCheck and PyYAML.

The [workflow checks](../scripts/check_workflows.py) require full action
commit IDs, coverage of all CI jobs by `green` and agreement between
the release matrix and [archive inventory](../scripts/release.py).
The [dependency check](../scripts/check_dependencies.sh) inspects the two
packages separately. The desktop uses the wgpu version selected by eframe.
The widget must stay free of the desktop stack.

The static checks include the [purr guardrails](../scripts/guardrails)
from revision `4efa53bf00671b7a77cc87d67bb2e0b94d4c4a18` and a negative
suite which deliberately triggers each diagnostic. Run `cargo deny --locked
check licenses sources` with cargo-deny to verify dependency licensing and
origins.

## When CI reuses a passing matrix

Every PR into `dev` or `main`, manual CI run and Sunday backstop runs the
full platform, license and model checks. The weekly run starts at 03:17 UTC
on the default branch. Select **CI → Run workflow** to request a full run
for either branch at any time.

On a protected push, [the evidence check](../scripts/ci_evidence.py)
requires one merged PR, a single-parent squash over the previous tip and
a complete successful PR run. GitHub's local model workflow record identifies
the tested merge even after the topic branch is deleted. Its parents must be
the previous tip and the PR head, and its Git tree must equal the pushed
tree. API errors, incomplete or ambiguous evidence, other merge shapes
and changes to CI definitions all select the full matrix.

Every run checks release integrity and compares 64 new panel snapshots
with a full-sort reference. Run `N` covers seeds `64N` through `64N + 63`.
Retries reuse the same range. Reproduce a run by copying its numeric ID
from the Actions URL, for example

```sh
PURR_TOP_QUEUE_RUN=53117156950 cargo test --locked -p purr-top --lib --no-default-features \
  panel::summary::tests::seeded_preview_matches_full_sort -- --exact --nocapture
```

The `green` job checks the expected results for the selected path.
The `no-harness` check on `main` runs separately on every promotion and push.

## Public interfaces

| Boundary | Contract |
| --- | --- |
| [PurrClient](../src/client/mod.rs) | Async reads and explicit job actions. Mutations are serialized. A failed mutation is never implicitly retried. |
| [Queue reader](../src/monitor.rs) | One read joins jobs, GPU telemetry and cached CPU capacity. A failed queue read retains the previous snapshot and marks it offline. |
| [Desktop](../src/app.rs) | A bounded channel carries action results. A watch channel keeps the latest snapshot available to both the window and the panel. |
| [Widget](../widget/src/main.rs) | Default stdout is one UTF-8 JSON object per line. `--once` exits after the first update. CLI mode omits history. |
| [GNOME connection](../src/panel/linux.rs) | The app publishes the same [frame](../src/panel.rs) in a private runtime directory on Linux. A single newline-terminated known job ID can request inspection. No mutation or log command is accepted. |

For data fields and host configuration see the [widget guide](widget.md).
The HTTP adapter is read-only. Test failures against a live scheduler should
be investigated separately from mock regressions.

## Formal checks and benchmarks

The required CI check includes both [Lean proofs](../proof/lean/README.md)
and the [TLC model and Rust replay](../proof/tla/README.md). Use Elan,
Java 21 and the TLA+ 1.8.0 tools jar. Run these commands from the project
root after setting `TLA2TOOLS` to the jar's path.

```sh
bash proof/lean/check.sh
export INSPECTOR_TRACE="$(mktemp)"
bash proof/tla/check.sh
cargo test --locked --bin purr-top inspector::replay::replay_tlc_graph -- --exact --ignored --nocapture
```

The [benchmark guide](performance.md) gives the release-mode driver and
defines each measured operation. These opt-in tests require explicit
inputs and separate commands.

## Native and scheduler checks

Two opt-in tests exercise external resources. The live check reads the
configured cluster and, when run under purr, inspects its own allocation.
The native gallery opens an X11 window and writes PNGs from wgpu. On a
headless Ubuntu host install `xvfb xauth mesa-vulkan-drivers` as well.
PR and nightly runs use the same [gallery script](../scripts/check_gallery.sh).
Pass a new output directory so earlier frames cannot satisfy a later run.

```sh
cargo test --locked --test live -- --ignored --nocapture
bash scripts/check_gallery.sh "$(mktemp -d)/frames"
```

On Windows, CI drives `wsl.exe` with the native widget and a Linux
[queue fixture](../widget/tests/queue.sh). It checks the displayed counts
and the exact CLI invocation. This exercises the WSL boundary without
submitting jobs or requiring a live scheduler.

The [packaging check](../scripts/package.sh) extracts each archive,
compares the binary with the build and runs the desktop help and a mock
widget query on matching hosts. On a cross-built Mac target it checks
the Mach-O architecture and bytes. Linux also installs the standalone
GNOME files in a temporary directory without enabling the extension.
See [release rehearsal](../CONTRIBUTING.md#releases) for the full matrix.

The [GNOME smoke test](../tests/panel.mjs) uses a private session bus, temporary
settings and a virtual Wayland monitor. It drives a virtual pointer and checks
all four screen edges, keyboard focus, dismissal and optional app handoff.
It needs `gnome-shell-test-tool`, `gnome-extensions` and `dbus-run-session`.
On systems without a working headless GBM renderer, add
`PURR_TOP_PANEL_SOFTWARE=1` for Bubblewrap and Mesa. Set
`PURR_TOP_PANEL_SCREENSHOT` to a PNG path in a dedicated directory to save
the native top and bottom captures.

```sh
cargo build --locked --release --workspace
PURR_TOP_PANEL_NO_APP=1 PURR_TOP_PANEL_PAPER=1 bash tests/panel.sh ./target/release/purr-top-widget
PURR_TOP_PANEL_WITH_APP=1 bash tests/panel.sh ./target/release/purr-top-widget
```

## Updating the figures

Use only mock workloads. Save the native gallery to a scratch directory.
For top and bottom GNOME screenshots, use the same folder with
`PURR_TOP_PANEL_SCREENSHOT` set to a path ending in `widget.png`. For
the standalone light view, set both the paper and no-app flags, then name
the bottom capture `widget-paper.png`. For Waybar, save a screenshot of
the module and its tooltip as `widget-waybar.png`.

Run `python3 -B scripts/gallery.py --from-dir "$PURR_TOP_SCREENSHOTS"`
from the repository root to update the supplied views. The SVG figures
in [the asset directory](../.assets) embed unchanged PNG captures so
native font rendering and GPU pixels survive on GitHub. The emblem is
a vector drawing. Run `python3 -B scripts/gallery.py` to check dimensions,
image encoding, the emblem and local documentation links.
