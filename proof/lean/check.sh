#!/usr/bin/env bash
# Run with the pinned toolchain. Keep the checkout free of generated oleans.
set -euo pipefail
cd "$(dirname -- "${BASH_SOURCE[0]}")"
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
export LEAN_PATH="$work"
modules=(PanelSelection DesktopOrder)
for module in "${modules[@]}"; do
    lean -DwarningAsError=true -o "$work/$module.olean" "$module.lean"
done

# Enforce the theorem contract from outside the implementation module.
cat > "$work/Audit.lean" <<'LEAN'
import Lean
import PanelSelection
import DesktopOrder
open Lean PanelSelection

example (k : Nat) (hk : 2 ≤ k) (kind : Classes) (xs : List Nat) (h : xs.Nodup) :
    preview k kind xs = specification k kind xs :=
  preview_correct k hk kind xs h

open DesktopOrder in
example (a b : Keys) (rows : List Nat) (p : Nat → Bool)
    (cached : Valid a rows) (same : Unchanged a b) (unique : UniqueIds b) :
    rows.filter p = rebuild b p :=
  filtered_exact a b rows p cached same unique

run_cmd do
  let env ← getEnv
  let allowed := [``propext, ``Classical.choice, ``Quot.sound]
  for mod in [`PanelSelection, `DesktopOrder] do
    let some idx := env.getModuleIdx? mod | throwError "Missing module {mod}"
    let mut count : Nat := 0
    for info in env.header.moduleData[idx]!.constants do
      if info.isAxiom then throwError "Unexpected axiom {info.name}"
      if !info.isTheorem then continue
      let deps ← collectAxioms info.name
      for dep in deps do
        unless allowed.contains dep do
          throwError "{info.name} depends on {dep}"
      count := count + 1
    if count == 0 then throwError "No theorems audited in {mod}"
    logInfo m!"{mod} passed the axiom audit on {count} declarations including generated lemmas."
LEAN
for module in "${modules[@]}"; do
    awk -v name="$module" '$1 == "theorem" { print "#print axioms " name "." $2 }' \
        "$module.lean" >> "$work/Audit.lean"
done
lean -DwarningAsError=true "$work/Audit.lean"

# Break both class slots. A syntax error alone cannot satisfy this check.
sed 's/if p x then keep 1/if false \&\& p x then keep 1/' PanelSelection.lean > "$work/Mutant.lean"
if lean "$work/Mutant.lean" > "$work/rejection" 2>&1; then
    echo 'A selector that ignores both reservations was accepted.' >&2
    exit 1
fi
grep -Fq 'preview 5 sampleKind' "$work/rejection"
grep -Fxq 'is false' "$work/rejection"
echo 'The missing-reservations mutant failed on the displaced champions example.'
for module in "${modules[@]}"; do
    "$(lean --print-prefix)/bin/leanchecker" --fresh --verbose "$module"
done
