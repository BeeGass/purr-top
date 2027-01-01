# Inspector mailbox

An inspector refresh can finish after the selection has changed. A job ID
alone cannot distinguish one visit from another. Opening, changing, or
closing the inspector issues a new selection, and the UI clears the previous
view. Each reply belongs to the selection captured when its read began.

The worker holds at most one read. It publishes through one replaceable slot
without waiting for the UI to consume the preceding reply. Once the UI takes
notice of a publication, it marks that publication read and accepts it only
if its ticket still owns the open inspector. Cancellation can save work even
when it loses a race with completion.

## Protocol and model

| State | Meaning |
| --- | --- |
| `generation`, `job` | Current selection. The empty job means closed. |
| `worker` | Captured ticket for the single active read, or an empty ticket. |
| `slot`, `unread` | Most recent completed receipt and whether the UI has observed it. Consuming a receipt clears the unread bit. |
| `rendered` | The last accepted receipt for the current selection. Payloads distinguish a result from an error. |

The model uses monotonically increasing integers to name allocations. The
Rust implementation uses fresh shared-allocation identities for the same
purpose. A captured ticket retains that identity while a worker or receipt
holds it. Two live tickets for separate visits to the same job remain
distinct. The Rust ticket includes the inspector tab and uses the same
identity check for tab changes. Unread replies can be replaced even when
they have the same ticket.

`ViewOwnsSelection` checks that the displayed receipt belongs to the exact
open selection after every interleaving. `IssuedBeforeUse` prevents a read,
slot, or view from referring to a future selection. `PublishedFromWorker`
checks that only the finishing worker can write a new receipt. The state types
have room for one active read and one pending receipt for any number of
publications. Returning every result would require more storage, producer
backpressure, or synchronous consumption. Coalescing explicitly permits
intermediate readings to be skipped.

`CurrentEventuallyRendered` checks that a selection held open eventually
shows a receipt for that ticket, including a backend error. The assumptions
are weak fairness for starting a read, completing a read, and consuming a
publication. A timed-out read counts as an error. `CurrentReceiptResolves`
checks that a pending current reply is either displayed, replaced, or made
obsolete by a selection change. The model abstracts timers, I/O, repaint,
and the body of a job detail. It allows stale work to finish and publish
after the user moves away. Runtime cancellation may remove those paths.

## Run and reproduce

Install a Java runtime and use a `tla2tools.jar` that supports TLC's
`-noGenerateSpecTE` and `-dump dot,actionlabels` flags. The checks also use
Python 3 from the command line.

```sh
TLA2TOOLS=/path/to/tla2tools.jar INSPECTOR_TRACE=/tmp/inspector.ndjson bash proof/tla/check.sh
```

On a scheduler-managed host, run the check through purr.

```sh
purr run --cpus 2 --mem 3G --time 5m --shards 1 --name purr-top-tlc -- \
  /usr/bin/env TLA2TOOLS=/path/to/tla2tools.jar INSPECTOR_TRACE=/tmp/inspector.ndjson \
  bash proof/tla/check.sh
```

| Configuration | Result |
| --- | --- |
| `InspectorSmall.cfg` | Safety and liveness passed for 118 reachable states and up to two selection changes. |
| `Inspector.cfg` | Safety and liveness passed for 578 reachable states and up to four selection changes. The graph contains 2,040 transitions. |
| `InspectorJobIdOnly.cfg` | `ViewOwnsSelection` failed as expected. The user selects A, starts a read, visits B, and returns to A. The old A reply then reaches the new A inspector. |

`trace.py` reads the actual TLC graph and requires concrete paths through
reselections, an unread receipt replacement, and close/reopen. It exports one
object per transition when `INSPECTOR_TRACE` is set. Each object has an
`action` field and the six model fields in its `from` and `to` states. Worker
tickets are `[generation, job]`, and receipts are
`[generation, job, outcome]`. Unset tickets and receipts use zero and empty
strings. The [Rust replay](../../src/inspector/replay.rs) restores each
pre-state with real watch channels and shared-allocation tickets, invokes
the inspector operation, and checks every post-state field. It requires
all 2,040 edges, including the ones that start with an unread or stale
result already in the slot.

```sh
INSPECTOR_TRACE=/tmp/inspector.ndjson cargo test --locked --bin purr-top replay_tlc_graph -- --ignored --nocapture
```

The replay checks the bounded mailbox contract. The production event loop,
the renderer, scheduler subprocesses, and rendering latency have separate
integration checks.
