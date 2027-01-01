import Init

/-!
# Reusing the desktop row permutation

Each position carries its primary key rank in the requested direction and
the spelling-sensitive ID rank in ascending order. Assign these ranks in one
common order for both snapshots. Other fields may change arbitrarily.
-/

set_option autoImplicit false

namespace DesktopOrder
noncomputable section

structure Keys where
  size : Nat
  primary : Nat → Nat
  id : Nat → Nat

def precedes (s : Keys) (i j : Nat) : Bool :=
  decide (s.primary i < s.primary j ∨
    (s.primary i = s.primary j ∧ s.id i ≤ s.id j))

def Unchanged (old new : Keys) : Prop :=
  old.size = new.size ∧
    ∀ i, i < old.size → old.primary i = new.primary i ∧ old.id i = new.id i

def Valid (s : Keys) (rows : List Nat) : Prop :=
  rows.Perm (List.range s.size) ∧ rows.Pairwise (fun i j => precedes s i j = true)

def UniqueIds (s : Keys) : Prop :=
  ∀ i j, i < s.size → j < s.size → s.id i = s.id j → i = j

/-- Independent rebuild: filter the raw indices first, then sort the survivors. -/
def rebuild (s : Keys) (p : Nat → Bool) : List Nat :=
  ((List.range s.size).filter p).mergeSort (precedes s)

theorem reuse_valid (old new : Keys) (rows : List Nat) (cached : Valid old rows)
    (same : Unchanged old new) : Valid new rows := by
  obtain ⟨perm, sorted⟩ := cached
  obtain ⟨size, key⟩ := same
  refine ⟨size ▸ perm, sorted.imp_of_mem ?_⟩
  intro i j hi hj before
  have a := key i (List.mem_range.mp (perm.subset hi))
  have b := key j (List.mem_range.mp (perm.subset hj))
  simpa only [precedes, a.1, a.2, b.1, b.2] using before

/-- Preserve multiplicities, indices and ordering, even with duplicate IDs. -/
theorem filtered_valid (old new : Keys) (rows : List Nat) (p : Nat → Bool)
    (cached : Valid old rows) (same : Unchanged old new) :
    (rows.filter p).Perm ((List.range new.size).filter p) ∧
    (rows.filter p).Pairwise (fun i j => precedes new i j = true) := by
  obtain ⟨perm, sorted⟩ := reuse_valid old new rows cached same
  exact ⟨perm.filter p, sorted.filter p⟩

theorem precedes_trans (s : Keys) (i j k : Nat) :
    precedes s i j → precedes s j k → precedes s i k := by
  simp only [precedes, decide_eq_true_eq]
  omega

theorem precedes_total (s : Keys) (i j : Nat) :
    precedes s i j || precedes s j i := by
  simp only [precedes, Bool.or_eq_true, decide_eq_true_eq]
  omega

theorem filtered_exact (old new : Keys) (rows : List Nat) (p : Nat → Bool)
    (cached : Valid old rows) (same : Unchanged old new) (unique : UniqueIds new) :
    rows.filter p = rebuild new p := by
  obtain ⟨perm, sorted⟩ := filtered_valid old new rows p cached same
  have rebuilt := List.mergeSort_perm ((List.range new.size).filter p) (precedes new)
  refine List.Perm.eq_of_pairwise ?_ sorted
    (List.pairwise_mergeSort (precedes_trans new) (precedes_total new) _)
    (perm.trans rebuilt.symm)
  intro i j hi hj ij ji
  have left := List.mem_range.mp (List.mem_filter.mp (perm.subset hi)).1
  have right := List.mem_range.mp (List.mem_filter.mp (rebuilt.subset hj)).1
  apply unique i j left right
  simp only [precedes, decide_eq_true_eq] at ij ji
  omega

/-- The low word is zero for a plain job, otherwise the task index plus one.
    The Rust parser rejects values that cannot fit in their word. -/
def pack (job low : Nat) := job * 4294967296 + low

theorem pack_fits (a b : Nat) (ha : a < 4294967296) (hb : b < 4294967296) :
    pack a b < 18446744073709551616 := by
  unfold pack
  omega

theorem pack_order (a b c d : Nat) (hb : b < 4294967296) (hd : d < 4294967296) :
    pack a b ≤ pack c d ↔ a < c ∨ (a = c ∧ b ≤ d) := by
  unfold pack
  omega

theorem descending_order (a b : Nat)
    (ha : a < 18446744073709551616) (hb : b < 18446744073709551616) :
    18446744073709551615 - a ≤ 18446744073709551615 - b ↔ b ≤ a := by
  omega

/-- Two rows have the same IDs and length, but their primary order reverses. -/
theorem primary_change_invalidates :
    let old : Keys := ⟨2, id, id⟩
    let new : Keys := ⟨2, (fun i => 1 - i), id⟩
    Valid old [0, 1] ∧ ¬ Valid new [0, 1] := by
  refine ⟨⟨.refl _, ?_⟩, fun h => ?_⟩
  · simp [precedes]
  · have bad := h.2
    simp [precedes] at bad

/-- Two equal primary keys still require the correct ID tiebreaker. -/
theorem id_change_invalidates :
    let old : Keys := ⟨2, (fun _ => 0), id⟩
    let new : Keys := ⟨2, (fun _ => 0), (fun i => 1 - i)⟩
    Valid old [0, 1] ∧ ¬ Valid new [0, 1] := by
  refine ⟨⟨.refl _, ?_⟩, fun h => ?_⟩
  · simp [precedes]
  · have bad := h.2
    simp [precedes] at bad

end
end DesktopOrder
