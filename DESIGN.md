# Desktop design

The job table stays visible while the user works. The expected starting
window is 1240 × 780 logical pixels. The minimum is 900 × 560.

Use [Spacious](.assets/spacious.svg) when following one or two jobs. Choose
[Compact](.assets/compact.svg) to monitor multiple users and cards. A user can
choose either preset and then change each display control independently in
[View](.assets/customize.svg). ID, name and state stay visible. At narrow widths
the open inspector temporarily drops lower priority columns to fit.

## Layout

| Element | Behavior |
| --- | --- |
| 52 px command bar | Sleeping cat, backend identity, search, optional CPU count, grouped GPU meters, settings gear and submission |
| 48 px scope bar, 40 px in Compact | All jobs, Active, Pending and History or individual states. Filter holds additional options on narrow screens. |
| Optional 112 px GPU strip | One column per physical card with fixed role labels. Job IDs link to the inspector. |
| Virtualized table | Sticky headings, 48 / 36 / 28 px rows, right-aligned measurements, 2 px selection edge |
| 420 px inspector | Anchored below the command bar. Overview, Timeline and Logs use independent scrolling. |
| 580 px submission dialog | Keep the action footer visible. Expand advanced fields on a populated draft or hidden validation error. |
| Settings | A full-window page with a persistent navigation rail, contextual reset and a scrollable work area. Keep the queue and inspector state when returning. |
| Footer | Sync age, capacity, recent reclaim count, layout and keyboard reference as space permits |

## Desktop bar

The [GNOME preview](.assets/widget.svg) uses the same sleeping cat, running ring,
pending clock, linked guest rings, CPU totals and owner/guest meters as the
desktop. Five rows fit inside a 390 px wide surface. Job names have a flexible
column beside fixed ID and elapsed columns. Job actions stay in the app.

Wait 220 ms before opening so a pointer crossing the bar does not flash
the queue. Allow 180 ms for the pointer to cross the gap to the preview.
Measure the icon and its surrounding bar on the current monitor, including
[bottom](.assets/widget-bottom.svg) and vertical placements. The preview takes
no modal grab. Esc dismisses it and still reaches the focused application.
The [standalone view](.assets/widget-paper.svg) omits app-only controls.
Waybar and Polybar use their own typography and placement rules.

## Color and type

Use [the Rust palette](src/ui/theme.rs) for every surface and status. The
Warm Graphite canvas is `#111214`, Warm Paper is `#F6F5F2`. The associated
amber accents are `#E09F3E` and `#B97714`. Status symbols, bar fills and text
have separate roles. Keep the original pigments for marks. The ink variants
and light primary button provide the extra contrast needed for small type.
The palette test checks text on base surfaces and composited status pills.
Amber is the default accent. Vermilion, Blue, Teal and Slate change interaction
colors while leaving scheduling state colors fixed. The three theme previews
share their palette and queue geometry with the rest of the interface.

Inter handles job names, controls and explanations. JetBrains Mono aligns
measurements, IDs, nodes and logs. Preserve unrounded values in job records.
Use an ellipsis and tooltip when the cell is too narrow.
Place elapsed bars under their own readings so they remain distinct from
memory. Use the same card order and node boundaries for the command bar's
GPU meters and the expanded strip.

## Interactions

Keyboard navigation and selection changes are immediate. Clicking into the
inspector or expanding the GPU strip uses a short ease-out. Reduce motion
disables those transitions and value interpolation. The row menu lives in a
dedicated gutter so hovering preserves the readings. Use a right-click or
`.` to open it directly. Confirmation belongs to the job ID, including when rows
resort. Only a successful cancellation starts the eight-second Undo window.

When telemetry identifies both jobs on a [shared GPU](.assets/lending.svg),
selecting either highlights the other and the assigned device. The inspector
keeps the active tab while moving between jobs. A new inspection starts on
Overview after closing the drawer.

In [Settings](.assets/appearance.svg), appearance changes are visible immediately.
The [shortcut map](.assets/keys.svg) links each command to the corresponding
key positions. Pressing job keys here only previews the binding.

## Review references

The [native gallery test](src/app/gallery.rs) captures the implementation
with the mock backend. Use it to check actual control placement and legibility.
