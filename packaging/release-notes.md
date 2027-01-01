# purr-top v{{version}} — Native job monitor and desktop bar widget

Follow a purr queue from a native window or from your desktop bar. Install
either component on its own. Both include a mock cluster for trying the
interface before connecting to a scheduler.

| Task | How to get started |
| --- | --- |
| Find a job | Press `/` to search, `j` or `k` to move, and Enter to inspect the selected job. |
| Understand a delay | Open the job’s scheduling explanation, inspect its history, and follow the log. |
| Track GPU lending | Press `g` to compare owner and guest activity on each card. |
| Try a submission | Press `n` in mock mode. Save a template, clone a job, or cancel and undo with `u`. |
| Check the queue from a bar | Use the GNOME preview or stream the widget’s JSON, Waybar, tooltip or text output. |

## Downloads

[All files]({{release}}) · [SHA256SUMS]({{download}}/SHA256SUMS) · [Installation]({{source}}/docs/installation.md) · [Release checks]({{run}})

| Platform | Desktop | Widget |
| --- | --- | --- |
| Ubuntu and Debian | [amd64 DEB]({{download}}/purr-top_{{version}}_amd64.deb) · [arm64 DEB]({{download}}/purr-top_{{version}}_arm64.deb) | [amd64 DEB]({{download}}/purr-top-widget_{{version}}_amd64.deb) · [arm64 DEB]({{download}}/purr-top-widget_{{version}}_arm64.deb) |
| Fedora | [x86-64 RPM]({{download}}/purr-top-{{version}}-1.x86_64.rpm) · [Arm64 RPM]({{download}}/purr-top-{{version}}-1.aarch64.rpm) | [x86-64 RPM]({{download}}/purr-top-widget-{{version}}-1.x86_64.rpm) · [Arm64 RPM]({{download}}/purr-top-widget-{{version}}-1.aarch64.rpm) |
| Arch Linux | [x86-64]({{download}}/purr-top-{{version}}-1-x86_64.pkg.tar.zst) · [Arm64]({{download}}/purr-top-{{version}}-1-aarch64.pkg.tar.zst) | [x86-64]({{download}}/purr-top-widget-{{version}}-1-x86_64.pkg.tar.zst) · [Arm64]({{download}}/purr-top-widget-{{version}}-1-aarch64.pkg.tar.zst) |
| Linux tar.gz | [x86-64]({{download}}/purr-top-{{version}}-x86_64-unknown-linux-gnu.tar.gz) · [Arm64]({{download}}/purr-top-{{version}}-aarch64-unknown-linux-gnu.tar.gz) | [x86-64]({{download}}/purr-top-widget-{{version}}-x86_64-unknown-linux-gnu.tar.gz) · [Arm64]({{download}}/purr-top-widget-{{version}}-aarch64-unknown-linux-gnu.tar.gz) |
| macOS | [Apple Silicon]({{download}}/purr-top-{{version}}-aarch64-apple-darwin.tar.gz) · [Intel]({{download}}/purr-top-{{version}}-x86_64-apple-darwin.tar.gz) | [Apple Silicon]({{download}}/purr-top-widget-{{version}}-aarch64-apple-darwin.tar.gz) · [Intel]({{download}}/purr-top-widget-{{version}}-x86_64-apple-darwin.tar.gz) |
| Windows x64 | [ZIP]({{download}}/purr-top-{{version}}-x86_64-pc-windows-msvc.zip) · [tar.gz]({{download}}/purr-top-{{version}}-x86_64-pc-windows-msvc.tar.gz) | [ZIP]({{download}}/purr-top-widget-{{version}}-x86_64-pc-windows-msvc.zip) · [tar.gz]({{download}}/purr-top-widget-{{version}}-x86_64-pc-windows-msvc.tar.gz) |

Linux binaries require glibc 2.39 or newer. The desktop uses Wayland or X11.
The [widget guide]({{source}}/docs/widget.md) covers GNOME Shell 48–50,
Waybar and Polybar. Install the scheduler separately for CLI access.
The HTTP backend is read-only.

## Verify and install

Match your download against `SHA256SUMS`. To check its GitHub build
provenance, run `gh attestation verify FILE --repo BeeGass/purr-top`.
On Ubuntu 24.04 or newer, run either command from the download folder.

```sh
sudo apt install ./purr-top_{{version}}_$(dpkg --print-architecture).deb
sudo apt install ./purr-top-widget_{{version}}_$(dpkg --print-architecture).deb
```

On NixOS, use `nix profile add 'github:BeeGass/purr-top/v{{version}}#default'`
or select `#widget`. On macOS and Windows, extract the archive for your CPU.
Run `purr-top --backend mock` to explore the desktop or
`purr-top-widget --backend mock --format tooltip --once` for a quick preview.
Both commands accept `--version`.

## Container

The [GitHub package](https://github.com/BeeGass/purr-top/pkgs/container/purr-top)
runs the headless widget on Linux amd64 and arm64. The default command
prints one simulated queue. Use the native desktop package for a window.

```sh
docker pull ghcr.io/beegass/purr-top:{{version}}
docker run --rm ghcr.io/beegass/purr-top:{{version}}
```

[Changelog]({{source}}/CHANGELOG.md) · [Verification]({{source}}/docs/API_AND_VERIFICATION.md) · [Report a problem](https://github.com/BeeGass/purr-top/issues/new/choose)
