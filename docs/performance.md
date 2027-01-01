# Queue and panel performance

At [the measured revision](https://github.com/BeeGass/purr-top/commit/32be1529758c0e127f27e29881e4c081b28f7f43),
for a queue of 25,000 simulated jobs, processing an elapsed-time tick
took **0.35 ms** and selecting the panel's five rows took **0.50 ms**.
The same operations at the [first push](https://github.com/BeeGass/purr-top/commit/6fe71e948cc6af3b4937a33af922507bf7923f33)
took 11.65 ms and 10.55 ms. These are medians for CPU work on prepared
snapshots. They exclude scheduler latency, process launch and GPU presentation.

![Five queue operations measured before and after the change](../.assets/queue-timing.svg)

## What changed

| Path | Work avoided | Correctness check |
| --- | --- | --- |
| [Desktop order](../src/ui/index.rs) | Reuse sorted row indices when the length, requested order, primary keys and full IDs at every position agree. On a miss, sort only the rows that match. | Lean proves the filtered permutation stays ordered. With unique IDs it equals a fresh sort. Differential tests exercise all twelve columns in both directions. |
| [ID sorting](../src/ui/index.rs) | Pack canonical job and optional array task IDs into one unsigned key before sorting. Already ordered input needs no key buffer. | The low word reserves zero for no task. Overflow, extra components and spelling-sensitive IDs use the general comparator. Lean checks the packing arithmetic and descending complement. |
| [Panel projection](../src/panel/summary.rs) | Keep the five newest candidates plus the newest pending and guest occurrences during a single scan. | Lean proves equality to the full-sort specification on distinct occurrence ranks. Rust differential tests cover duplicate IDs, array tasks, mixed statuses and large permutations. |
| [Inspector](../src/inspector.rs) | Retain only the latest unread result. A new job or tab invalidates the previous ticket, even after returning to the same job. | TLC checks safety and progress under weak fairness. A deliberately ID-only matcher accepts a stale result. The Rust test replays all 2,040 transitions over 578 reachable states. |
| [Submit dialog](../src/ui/submit.rs) | Reuse command validation and redacted previews across unchanged frames. | Tests exercise same-frame edits, backend changes, template loads and clipboard output. |
| [GNOME panel](../gnome/preview.js) | Redraw only changed markers, elapsed bars and GPU samples. Reposition on geometry changes. | A virtual pointer traverses all four screen edges. A live demo tick redrew four changing meters and zero static status symbols. |

The inspector reads status and the current tab's supplementary data. Cloning
only needs the specification. Timeouts can require an extra event read to
distinguish a reclaimed GPU. Polling stops behind a modal or Settings and
for a frozen log tail. A previously started CLI follower can remain alive
for its 25-second idle lease. The text widget skips history, GPU and CPU
queries. Plain queue counts still include running guests.

## What is optimal

The [Lean development](../proof/lean/README.md) proves a worst-case
linear lower bound for inspecting an unsorted list without an auxiliary
index. The five-row algorithm makes at most **6n + 25** rank comparisons
for *n* active rows. It attains the linear growth bound with constant
candidate storage. A smaller candidate buffer can drop a required filler.
This does not establish the best possible constant, machine-code timing
or whole-application optimality. It assumes the stable rank order supplied
by the Rust comparator.

The [inspector model](../proof/tla/README.md) separately checks two finite
generation bounds. The replay uses the actual selection, publication and
consumption channels. The abstraction excludes process I/O, wall-clock
deadlines and rendering. Job mutations retain their reliable serialized
queue and never enter the replaceable inspector slot.

## Reproduce the measurements

Run the two commands in this checkout, in the same allocation and with
the same Rust toolchain. The [driver](../scripts/measure.sh) unpacks the
baseline into scratch space and injects the same [measurement harness](../src/ui/measure.rs)
into both builds. Each revision gets a separate Cargo target directory.
The driver writes CSV to standard output and fails unless it gets all
seven operations at each of the three queue sizes. The recorded results
above predate the shared ID key and the filter-first cache miss path.

```sh
bash scripts/measure.sh 6fe71e948cc6af3b4937a33af922507bf7923f33
bash scripts/measure.sh
```

These runs used Rust 1.101.0 on Ubuntu x86-64, on a Ryzen 9 9950X3D in a
10-CPU, 12 GiB allocation. The release profile used the same optimization
flags on both revisions. The deterministic fixture shuffles array IDs,
uses two partitions and mixes running, pending and guest jobs. Each path
has four warm-up operations followed by fifteen timed batches. The
[measurement table](measurements.csv) gives per-operation medians and the
second smallest and second largest batch values in nanoseconds.

| Median time | 24 jobs | 1,000 jobs | 25,000 jobs |
| --- | ---: | ---: | ---: |
| Panel selection | 2.46 → 1.13 µs | 293 → 20.6 µs | 10.55 → 0.50 ms |
| Tick, ID order | 2.81 → 0.31 µs | 298 → 9.87 µs | 11.65 → 0.35 ms |
| All IDs changed | 2.84 → 2.58 µs | 302 → 21.7 µs | 11.74 → 0.75 ms |
| Alternating name and node searches | 0.71 → 0.62 µs | 38.1 → 26.9 µs | 3.09 → 0.96 ms |
| Tick, priority order | 0.71 → 0.39 µs | 131 → 13.2 µs | 6.98 → 0.42 ms |
| Warm table frame | 123 → 121 µs | 122 → 120 µs | 122 → 120 µs |

A frame measures egui layout and paint commands for a 1240 × 780 queue.
The frame timings are close enough to treat as unchanged. Navigation
measures only movement between adjacent rows in memory. It excludes input
dispatch and rendering. Expect timing variation across machines and load.

## Release packaging

Separate Linux release builds with thin link-time optimization and stripped
symbols reduced the desktop binary from 27,031,384 to 20,107,712 bytes and
the widget from 6,469,792 to 4,661,056 bytes on the same source. This trades
additional link time and symbol information for a smaller distribution.
Keep a development build when investigating a crash. The benchmark driver
explicitly uses the original release flags on both sides to isolate the
runtime algorithm changes.
