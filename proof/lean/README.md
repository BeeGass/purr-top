# Desktop ordering and panel selection

Both proof modules use Lean 4.37.1 and import only `Init`. Run the
[checker](check.sh) from the repository root with Elan installed.

```sh
bash proof/lean/check.sh
```

On a scheduler-managed host, run the same command in an allocation.

```sh
purr run --cpus 2 --mem 6G --time 4m --shards 1 --name purr-top-lean -- \
  /usr/bin/env bash proof/lean/check.sh
```

## When the desktop can reuse a sorted index

[DesktopOrder](DesktopOrder.lean) models the [index](../../src/ui/index.rs)
as a sorted permutation of exactly the snapshot positions. For a fixed
column and direction, `Keys.primary` ranks the selected column in that
direction. `Keys.id` ranks the complete ID in ascending order for ties,
including its spelling. Ranks are assigned in a common order across the
two snapshots. `RowOrder::invalidate_changed` checks equal lengths and
unchanged IDs and primary values at every position. `filter_into` separately
requires the same column and direction. On a cache miss it filters before
sorting and only caches the result if it contains every input position.

- `reuse_valid` transfers the sorted permutation to the updated snapshot.
  `filtered_valid` proves exact multiplicities and sortedness after applying
  any new predicate, including a search, partition or state selection.
- `filtered_exact` proves equality to an independent filter-then-sort
  rebuild when IDs are unique. Duplicate IDs still satisfy the permutation
  and order guarantees. Fully tied rows can have multiple valid orders.
- `primary_change_invalidates` and `id_change_invalidates` demonstrate two
  row updates that break sortedness if a check is omitted.
- `pack_fits`, `pack_order` and `descending_order` check the arithmetic of
  the [numeric key](../../src/model.rs) shared by the table and panel.
  The high word contains the job number.
  The low word is zero for a plain job, or the task number plus one. Both
  words must fit in 32 bits. Subtracting a packed key from the maximum
  unsigned 64-bit value reverses the order. Rust tests cover conversion
  from text, bit operations and fallback to the general comparator.

## Why the panel needs only five candidates and two reservations

The [panel proof](PanelSelection.lean) concerns the compact queue preview.

The reference sorts all active job occurrences by descending job ID. Input
position breaks ties, so even two records with identical IDs have distinct
ranks. Lower ranks come first. The reference reserves the first pending job
and first guest when present. It fills the remaining places from the ordered
list, skipping the reserved occurrences, then returns the result in rank order.

`preview_correct` proves **exact equality of the ordered lists** for every
finite list of distinct occurrence ranks, every assignment of statuses and
every capacity of at least two. The input can be empty. There is no bound on
the queue length. The application uses five places.

| Rust operation in [the selector](../../src/panel/summary.rs) | Lean declaration | What the proof establishes |
| --- | --- | --- |
| `Row::cmp` | `earlier` | The model uses a numeric embedding of the strict occurrence order. |
| `Newest::insert` | `keep_take`, `keep_sorted` | Inserting into a truncated prefix yields the same first rows as sorting the enlarged queue. |
| `Preview::observe` | `advance`, `resume`, `scan_correct`, `capacity` | Every consumed prefix retains the newest five and at most one row per reserved status. |
| `Preview::finish` | `truncate_fillers`, `selected_bound`, `finalize_correct` | Deleting at most *r* reserved identities from the first five leaves enough fillers. Final insertion preserves the required order. |

## Bounds and assumptions

- `panel_comparison_bound` bounds calls to the rank comparator by
  **6n + 25** for *n* active occurrences. The scan compares with at most five
  retained rows and one class winner per input. At most five rows enter the
  final insertion pass. The bound excludes ID parsing cost, copies, status
  counting, rendering and scheduler I/O.
- `inspection_lower_bound` proves that every position must be observed on an
  all-running input of distinct positive ranks, under the assumption that
  the observed values and input length determine the answer. Any unread
  position could hold rank zero. This gives a worst-case linear lower bound
  for exact selection from an unsorted list without an auxiliary index.
- `necessary_capacity` shows that a selector retaining rows for later output
  without rereading them needs at least *k* identities on an all-running
  queue of length at least *k*. The two reserved slots are additional
  bookkeeping. No claim is made that seven total slots is the global minimum.
- The Rust differential tests compare the production selector and its cached
  ID comparator against the full-sort implementation. Lean assumes the stated
  rank order. Parsing, array indexing, generated machine code and elapsed
  runtime remain outside the proof.

## Verification

The checker builds in a temporary directory, treats warnings as errors,
checks the external theorem signatures, audits every theorem declaration
against `propext`, `Classical.choice` and `Quot.sound`, and replays each module
and its imports with `leanchecker --fresh`. It also disables both reservation
updates in a temporary copy. The checker requires that the displaced-champions
test then proves the expected result false. A separate kernel-checked example
exhibits the filler lost by reducing the main buffer to four slots.
