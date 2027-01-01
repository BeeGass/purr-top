# Install and run

## Prebuilt downloads

Choose **purr-top** for the desktop or **purr-top-widget** for a desktop
bar. They work separately. The [release page](https://github.com/BeeGass/purr-top/releases/latest)
links each platform and its checksum file. Check the SHA-256 digest of
your download against `SHA256SUMS` and run
`gh attestation verify FILE --repo BeeGass/purr-top` to check build provenance.
Linux binaries require glibc 2.39 or newer. Build from source on older hosts.

On Ubuntu 24.04 or newer, run either command in the download directory.
The desktop package installs an application launcher. The widget package
includes [GNOME, Waybar and Polybar integration](widget.md#gnome).

```sh
sudo apt install ./purr-top_0.1.0_$(dpkg --print-architecture).deb
sudo apt install ./purr-top-widget_0.1.0_$(dpkg --print-architecture).deb
```

On Fedora, use `sudo dnf install ./purr-top-0.1.0-1.$(uname -m).rpm`.
On Arch Linux, use `sudo pacman -U ./purr-top-0.1.0-1-$(uname -m).pkg.tar.zst`.
For the widget, substitute `purr-top-widget` for `purr-top`. Each Linux
archive also works from an extracted directory without a system install.

On macOS, extract the Apple Silicon (`aarch64`) or Intel (`x86_64`) archive.
On Windows x64, extract the ZIP and use PowerShell in its inner directory.
Run `./purr-top --version` or `./purr-top-widget --version` to check the build.
Use `--backend mock` for a first look without a scheduler. The GitHub build
attestations cover the downloads. The executables do not carry Apple
notarization or Windows Authenticode signatures.

## Container

The [GitHub package](https://github.com/BeeGass/purr-top/pkgs/container/purr-top)
contains the headless widget for Linux amd64 and arm64. It runs as a nonroot
user. Its default command prints a simulated queue and exits.

```sh
docker pull ghcr.io/beegass/purr-top:0.1.0
docker run --rm --read-only --network none ghcr.io/beegass/purr-top:0.1.0
docker run --rm ghcr.io/beegass/purr-top:0.1.0 --version
```

For a live read-only view, set `PURR_ADDR` to a scheduler HTTPS endpoint
reachable from the container and supply `SLURM_JWT` if required.

```sh
docker run --rm --read-only -e PURR_ADDR -e SLURM_JWT \
  ghcr.io/beegass/purr-top:0.1.0 --backend http --format json --once
```

Use the native packages for the window, GNOME extension and local CLI
connection. The container runs independently of the desktop session.

## Build from source

Run these commands from the `purr-top` directory. Outside the Nix shell, install
the pinned Rust toolchain with [rustup](https://rustup.rs/). The [widget](widget.md) has no graphics dependencies. The GUI
needs a desktop session and a graphics driver supported by wgpu. Mock mode
works without a scheduler. For live jobs, first check that `purr queue` works
for the same user and environment that will launch the GUI.

## Ubuntu

Install the build tools, [eframe dependencies](https://github.com/emilk/egui/blob/main/crates/eframe/README.md),
and the Wayland, X11 and graphics libraries.

```sh
sudo apt update
sudo apt install build-essential pkg-config libwayland-dev libxkbcommon-dev \
  libxkbcommon-x11-dev libx11-dev libx11-xcb-dev libxcursor-dev libxi-dev \
  libxrandr-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev \
  libgl-dev libegl-dev libvulkan1
cargo build --release --locked
./target/release/purr-top --backend mock
```

`libvulkan1` supplies the loader. For a Mesa system install `mesa-vulkan-drivers`
as well, or use the Vulkan driver supplied by your GPU vendor. Both Wayland
and X11 are compiled in. For a local scheduler, follow the
[purr installation guide](https://github.com/BeeGass/purr/blob/main/docs/installation.md#one-machine),
then launch `./target/release/purr-top --backend cli`.

## NixOS

With flakes enabled, install a pinned revision directly with
`nix profile add 'github:BeeGass/purr-top/v0.1.0#default'` for the desktop
or `nix profile add 'github:BeeGass/purr-top/v0.1.0#widget'` for the widget.

Enable `nix-command` and `flakes`. The flake provides a development shell and
an installed wrapper for `x86_64-linux` and `aarch64-linux`.

```sh
nix develop -c cargo run --locked -- --backend mock
nix build .#default
./result/bin/purr-top --backend mock
nix run . -- --backend cli
```

The shell and wrapper supply `LD_LIBRARY_PATH` for Wayland, XKB, X11, Vulkan
and GL. Keep the host graphics driver enabled (`hardware.graphics.enable = true;`
on NixOS). Install the scheduler separately for CLI mode.

## macOS

Install the Command Line Tools with `xcode-select --install`, then install
Rust and build the native app. wgpu uses Metal on supported Macs.

```sh
cargo build --release --locked
./target/release/purr-top --backend mock
```

For live jobs, install the macOS purr client and configure the
[login connection to a Linux cluster](https://github.com/BeeGass/purr/blob/main/docs/installation.md#a-laptop).
With the login service running, verify `purr queue`, then run
`./target/release/purr-top --backend cli`. The job's working directory must
exist at the same absolute path on the Mac and the Linux cluster.

## Windows and WSL 2

Install the MSVC Rust toolchain and Visual Studio Build Tools with the
**Desktop development with C++** workload and a Windows SDK. Build and run
the native GUI in PowerShell.

```powershell
cargo build --release --locked
.\target\release\purr-top.exe --backend mock
```

For a local daemon install WSL 2 (`wsl --install`) with a systemd-enabled
Linux distribution. The [upstream Windows package](https://github.com/BeeGass/purr/blob/main/docs/installation.md#windows)
provides an `install.ps1 -Service` option that starts the daemon in WSL
and installs the Windows `purr.exe` forwarding client. In a new PowerShell
window, run `purr.exe queue` and then
`.\target\release\purr-top.exe --backend cli`.

If purr is installed only inside the default WSL distribution, use Linux
paths for both the executable and the job's working directory.

```powershell
$env:PURR_BIN = "/usr/local/bin/purr"
wsl.exe --exec $env:PURR_BIN queue
.\target\release\purr-top.exe --backend cli --wsl
```
