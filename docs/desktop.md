# Using the desktop app

## First look

Run `cargo run --locked -- --backend mock` to try 24 simulated jobs on four
nodes with eight GPUs. The demo advances while the window is open. It simulates
submissions, logs, preemption and recovery without executing commands.

Select **View** or the layout name in the footer. Choosing a preset sets
starting values for the visibility controls. Customize them individually
afterwards. **Reset** restores the spacious preset.

| Layout | Row height | Visible by default |
| --- | ---: | --- |
| [Spacious](../.assets/spacious.svg) | 48 px | Job names lead. Shared cards show the other job below the name. CPUs, GPU and memory have separate sortable columns. |
| Standard | 36 px | Partition, priority, CPU totals in the command bar and individual state filters. |
| [Compact](../.assets/compact.svg) | 28 px | All twelve columns, per-card utilization and persistent action buttons. |

### Settings

Click the **gear** beside **Submit job**, or press **Ctrl+,** on Windows
and Linux or **Cmd+,** on macOS. Changes apply immediately and save locally.
**Back to jobs** or **Esc** returns to the current filter, selection and inspector.
The [View menu](../.assets/customize.svg) keeps common layout controls within reach.

| Page | What you can change |
| --- | --- |
| [Appearance](../.assets/appearance.svg) | Preview Warm Graphite, [Warm Paper](../.assets/paper.svg) or System. Select an accent, reduce motion or turn off window restoration. If the desktop provides no system theme, System uses your last manual choice. |
| [Job table](../.assets/preferences-table.svg) | Choose a density preset and columns. Adjust filters, actions, dividers, elapsed bars and seconds. |
| [Monitoring](../.assets/monitoring.svg) | Set independent table and inspector polling intervals. Choose CPU and GPU readouts, log following and local or UTC timestamps. |
| [New jobs](../.assets/new-jobs.svg) | Set CPU, GPU, memory and time defaults for blank jobs or choose a saved starting template. Templates keep their own values. Opening a form never submits a job. |
| [Shortcuts](../.assets/keys.svg) | Select a key or press a job shortcut to preview its action. The preview does not send scheduler commands. |

### Working with jobs

- Use **Active** for all running jobs including guests, **Pending** for waiting
  jobs and **History** for other outcomes. Search by ID, name, user or node.
  The counts reflect your search and partition. **Filter** lets you combine
  individual states. Click a column heading to sort, then click it again to reverse.
- The **GPU** count is allocated cards divided by physical cards. For up to
  16 cards the meters are grouped by node. Each shows measured owner compute
  in green and guest compute in violet. Hover to identify the card. Click to
  see measured owner and guest percentages, idle times and job IDs.
  Missing samples are explicitly marked. Click either job ID, or follow a
  **Lends to** or **Borrows from** link to inspect the [shared card](../.assets/lending.svg).
- Click a row to see [why it is waiting](../.assets/overview.svg), its specification,
  placement, [timeline](../.assets/timeline.svg) and [logs](../.assets/logs.svg). Click a suggestion to copy it. In **Logs**,
  scroll up or pause auto-scroll to freeze the visible tail. Resume to jump
  to the latest output. **Copy all** copies the displayed tail.
- Use the row’s **…** menu, right-click or press `.` for job actions.
  **Clone** opens an editable draft. **Rerun** immediately asks the scheduler
  to replay the job. **Cancel** requires confirmation. The toast offers
  **Undo** for eight seconds. A restored running job starts over. Site retention
  and `UndoWindow` determine whether the controller accepts the request.
- **Submit job** focuses the command editor. Enter a command and a name to
  see the CLI preview. Click a complete preview to copy it. Durations can be
  written as `01:30:00`, `45m` or `1h30m`.
  [Advanced options](../.assets/advanced.svg) include per-line `KEY=VALUE` entries,
  working directory, node count, priority, GPU type, guest mode and checkpoint
  command. **Save template** uses the job name as the template key and asks before
  replacement.

| Key | Action |
| --- | --- |
| `/` | Focus search |
| `j` / `k` or ↓ / ↑ | Move selection and update the open inspector |
| Enter | Inspect the selected job |
| `.` | Open the selected job’s menu, then use ↑ / ↓ and Enter |
| `n` | New job |
| `g` | Toggle GPU strip |
| `u` | Undo the cancellation shown in the toast |
| `r` | Refresh now |
| Ctrl+, or Cmd+, | Open or close Settings |
| Esc | Leave search, dismiss confirmation, close a form or inspector, or return from Settings |

Typing in a field suppresses job shortcuts. **Shortcuts** in the lower right
opens the reference in the app.

## Connect to a scheduler

An explicit `--backend mock|cli|http` wins. Without a flag, `--wsl` selects
CLI first, then a nonempty `PURR_ADDR` selects HTTP, then `PURR_BIN` or
`PURR_RUN_DIR` selects CLI. With none set, the app starts in mock mode.
A disconnected live session retains the last snapshot, marks it offline and
retries with backoff. It never switches to synthetic data.

### CLI

```sh
purr queue
PURR_BIN=/usr/local/bin/purr cargo run --locked -- --backend cli
```

The CLI uses the purr 0.2.0 [native commands](https://github.com/BeeGass/purr/blob/main/docs/commands.md).
It merges `queue --json` with up to 100 records from `history --json` in the
current user's default history window. The 24-hour count includes distinct
reclaimed jobs found in those records or observed during this session.
The adapter also reads `status`, `why`, `gpus --json`, `scontrol --json show nodes`,
`events --follow` and `logs -f`. A log tail is limited to 256 lines and 64 KiB.
The queue polls once a second and the inspector every two seconds by default.
Each can be set to 1, 2, 5 or 10 seconds. Bursts of events coalesce and can
wake the queue before the next poll. Timeouts on mutations are reported
without automatically retrying them. Refresh before resubmitting.

The command field uses shell-style quoting to separate **arguments**. The
adapter passes the arguments directly to the executable, without expanding
variables, pipes or redirections. Review cloned commands from other sessions
because purr can return a joined string without the original quoting. The last
32 local submissions retain command and environment details in memory.
Rerun uses `purr rerun ID` and requires a replayable job or retained bundle.
Undo sends the confirmed ID explicitly to avoid restoring another client's
cancellation.

The `purr batch` interface accepts one node, automatic priority (`0`) and
no custom checkpoint command. The form reports unsupported CLI settings
before submission. Time limits round up to whole minutes at the scheduler.
To request GPU shards, set GPU type to `shard` and enter the shard count
under GPUs. Guest mode selects `sweep` for the standard `main` / `sweep`
pair. The controller determines lending eligibility through `Lend=yes` and
`Spare=yes`. For other sites enter the appropriate partition.

### HTTPS preview

```sh
PURR_ADDR=https://scheduler.example.org:6820 \
PURR_TLS_CA=/path/to/cluster-ca.pem \
PURR_TLS_CERT=/path/to/client.pem \
PURR_TLS_KEY=/path/to/client-key.pem \
cargo run --locked -- --backend http
```

This read-only adapter requires TLS 1.3. A bare host defaults to HTTPS.
The CA bundle is optional. For mutual TLS supply the client certificate
and private key together in PEM format. The optional `SLURM_JWT` environment
variable supplies a bearer token. Redirects are disabled.

The adapter reads jobs, job details and node totals from
`/slurm/v0.0.44/` and consumes server-sent events at `/events` on the
[REST gateway](https://github.com/BeeGass/purr/blob/main/docs/rest.md).
It shows the controller's state reason. Use CLI for the complete why report,
timeline, GPU strip, live logs and job actions.

## Local data

`settings.json` stores preferences, default resources and the optional
starting template name. A background writer combines rapid edits and
flushes the final window geometry at exit when restoration is enabled.
`templates.json` stores named drafts. Both use
atomic file replacement. A malformed file is reported and preserved.

| Platform | Directory |
| --- | --- |
| Linux | `$XDG_CONFIG_HOME/purr-top` or `~/.config/purr-top` |
| macOS | `~/Library/Application Support/purr-top` |
| Windows | `%APPDATA%\purr-top\config` |

**Keep secrets out of drafts.** Environment values are stored in plaintext
in templates and passed as job arguments when using the CLI. The preview
redacts environment values. Commands, logs and scheduler records can still
contain sensitive data.
