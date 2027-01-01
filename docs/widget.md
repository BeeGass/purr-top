# Desktop bar widget

The app and read-only widget install independently. Choose the widget
from the [prebuilt downloads](installation.md#prebuilt-downloads) or run the command
for the component you want from this checkout. Both can share a Cargo
installation directory. Only the app builds egui and wgpu.

| Component | Install | Try it |
| --- | --- | --- |
| Desktop app | `cargo install --locked --path . --bin purr-top` | `purr-top --backend mock` |
| Widget | `cargo install --locked --path widget` | `purr-top-widget --backend mock --format tooltip --once` |

For Nix, use `nix build .#default` for the app and `nix build .#widget`
for the widget. The latter includes the GNOME extension and custom bar
examples. Building the widget requires Rust and the usual compiler and
linker tools. It works without a display or desktop graphics libraries.

## GNOME

![GNOME cat and compact queue, with the desktop app available](../.assets/widget.svg)
![The independent widget on a bottom bar in Warm Paper](../.assets/widget-paper.svg)

The DEB, RPM and Arch widget packages install the extension system-wide
and leave your desktop preferences unchanged. Sign out and back in, then
enable **purr-top** in Extensions or run
`gnome-extensions enable purr-top@beegass.github.io`. Packaged Waybar and
Polybar examples live in `/usr/share/purr-top/examples/`.

For a source build or extracted widget archive, run
`bash gnome/install.sh --enable` after adding the widget to your `PATH`.
This installs the cat for your account, turns on GNOME's user
extensions switch and adds `purr-top@beegass.github.io` to the enabled list.
Omit `--enable` to install files only. **Sign out and back in** for GNOME
Shell to discover a new local extension. Use the Extensions app to turn
the cat on or off. The extension targets Shell 48–50.

If the binaries are outside your desktop's search path, pass the widget
executable and optionally the desktop executable. The installer links these
paths, so choose a stable location. For example, after a local release build,
run `bash gnome/install.sh --enable ./target/release/purr-top-widget ./target/release/purr-top`.

- Rest the pointer over the cat. Move into the preview to keep reading.
  Move away or press **Esc** to dismiss it. The preview leaves keyboard
  focus in your current application.
- The preview follows the panel on its monitor. It opens above a
  [bottom bar](../.assets/widget-bottom.svg) and inward from a side bar. A custom
  GNOME panel needs to host the Shell status-area button.
- Counts cover the whole queue. Running includes guests. The five rows
  favor recent IDs and keep a pending job and a guest in view when present.
  Green and violet GPU segments show owner and guest compute. A dash marks
  missing measurements. The short bars under each time show elapsed / limit.
- With the desktop app available, click the cat or **Open purr-top** to open
  or raise the window. Click a job to inspect it. Without the app, the
  widget continues showing live jobs and hides the launch controls.

The widget defaults to the local purr **CLI**, or HTTP when `PURR_ADDR`
is set. Set `PURR_TOP_PANEL_BACKEND` to `mock`, `cli` or `http` in GNOME's
session environment to override this choice. The standalone helper runs
only while the GNOME preview is open. It reads the saved appearance and
refresh interval. If purr-top is already open, the preview uses that
window's backend and current snapshot, including any mock changes, over
a per-process socket in the user's private `XDG_RUNTIME_DIR`. The protocol
excludes commands, environment variables and logs. The only request back
to the window is a job ID for inspection.

## Waybar, Polybar and custom panels

Put `purr-top-widget` on the bar's `PATH`. Each example works on its own
or as a module in your existing configuration. Both select the live CLI.
Replace `--backend cli` with `--backend mock` to try the demo.

| Host | Integration |
| --- | --- |
| [Waybar](../.assets/widget-waybar.svg) | Copy the [custom module](../examples/waybar/config.jsonc), [styles](../examples/waybar/style.css) and [cat.svg](../.assets/cat.svg). Keep the SVG beside the stylesheet. Waybar shows its own hover tooltip with job rows. Leave the module's interval unset and keep `escape` false because the widget escapes dynamic text. |
| Polybar | Use the [bottom bar example](../examples/polybar/config.ini) or copy its `module/purr-top` section with `tail = true`. The module shows counts and can open the app on click. |
| Other bars | Read one JSON object per line from `purr-top-widget --format json`, or use `--format text` for a single-line label and `--format tooltip --once` for a plain multiline preview. Your bar controls positioning, hover and click behavior. |

The bar outputs stream at the saved refresh interval. Use `--interval 5`
to request five seconds or `--once` for a host that polls its own command.
Text mode reads just the live queue. Consecutive failed reads use a minimum
retry interval of 2, 4, 8 and then 16 seconds, retaining a longer configured
interval. A successful update restores the usual cadence.
The [JSON frame](../src/panel.rs) has `backend`, `offline`, `light`, `accent`
and a nullable [summary](../src/panel/summary.rs). A disconnected stream can
retain the last readings with `offline: true`. No widget output mutates jobs.

The GNOME popover is specific to GNOME Shell. The output formats can also
be consumed by custom hosts on other platforms. For a WSL scheduler, use
`purr-top-widget --wsl --format text`.
