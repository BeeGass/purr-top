# purr-top

## Platform and stack

Native desktop software for macOS, Windows, Wayland and X11. Rust, egui,
wgpu and an asynchronous purr client. The desktop binary and the terminal
command `purr top` coexist.

The optional `purr-top-widget` is a separate, read-only Rust package. GNOME
hosts the hover preview. Waybar, Polybar and other custom bars can consume
the widget's streaming output without installing the desktop app.

## Workflows

People submitting compute jobs need to tell which work is running, why other
work is queued and who can reclaim a lent card. They inspect placement, logs
and history without losing their place, then clone, rerun or cancel a job.
The queue must remain usable offline. A simulated cluster must always identify
itself. Changes to live jobs require an explicit action and a visible outcome.

## Direction contract

The queue owns the window. In the default 1240 × 780 view, a 52 px command
bar and a 48 px scope bar sit above the sticky header. State symbols and
linked job IDs identify owners and guests. Numeric columns stay aligned.
Choosing a job brings a 420 px inspector in from the right. Keyboard navigation
keeps the selection visible. The 580 px form leaves the queue in place.
The settings gear opens a dedicated workspace. Theme, layout, monitoring
and job defaults can be adjusted without disturbing the current inspection.
The shortcut reference doubles as a safe place to try the bindings.

The supplied Warm Graphite and Warm Paper palettes, Inter and JetBrains Mono,
and sleeping cat motif define the product. Use readable ink on the specified
tints. The [spacious view](.assets/spacious.svg)
starts with just the essentials. The [compact view](.assets/compact.svg)
puts per-card telemetry, filters, sorting and actions in reach at once.
