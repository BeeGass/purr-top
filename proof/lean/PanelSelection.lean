import Init

/-!
# Bounded panel selection

A natural number denotes the unique rank of an active **occurrence** under
the stable newest-first job ordering. The smaller rank wins. Equal user-facing
IDs are distinguished by input position before assigning ranks.

`scan_correct` relates every prefix of the streaming selector to a full sort.
`preview_correct` proves equality of the complete, ordered result with the
sort-first specification after reserving the newest pending and guest jobs.
-/

set_option autoImplicit false

namespace PanelSelection
noncomputable section

inductive Kind where
  | running | pending | guest
  deriving DecidableEq

abbrev Classes := Nat → Kind

def earlier (x y : Nat) : Bool := decide (x ≤ y)

abbrev Sorted (xs : List Nat) := xs.Pairwise (fun x y => earlier x y = true)

def ordered (xs : List Nat) : List Nat := xs.mergeSort earlier

def first (p : Nat → Bool) (xs : List Nat) : List Nat :=
  (xs.filter p).take 1

def isKind (kind : Classes) (tag : Kind) (x : Nat) := decide (kind x = tag)

def champions (kind : Classes) (sorted : List Nat) : List Nat :=
  first (isKind kind .pending) sorted ++ first (isKind kind .guest) sorted

def available (reserved : List Nat) (i : Nat) := !(reserved.contains i)

/-- Unbounded reference. Sort everything before choosing either mandatory row. -/
def specification (k : Nat) (kind : Classes) (xs : List Nat) : List Nat :=
  let all := ordered xs
  let reserved := champions kind all
  ordered (reserved ++ (all.filter (available reserved)).take (k - reserved.length))

/-- Each champion is a singleton or empty. Rows may also occur in the top prefix. -/
structure State where
  top : List Nat
  pending : List Nat
  guest : List Nat

def insert (x : Nat) : List Nat → List Nat
  | [] => [x]
  | y :: ys => if earlier x y then x :: y :: ys else y :: insert x ys

def keep (k x : Nat) (xs : List Nat) : List Nat :=
  (insert x xs).take k

def promote (p : Nat → Bool) (x : Nat) (xs : List Nat) : List Nat :=
  if p x then keep 1 x xs else xs

def step (k : Nat) (kind : Classes) (s : State) (x : Nat) : State :=
  ⟨keep k x s.top, promote (isKind kind .pending) x s.pending,
    promote (isKind kind .guest) x s.guest⟩

def scan (k : Nat) (kind : Classes) (xs : List Nat) : State :=
  xs.foldl (step k kind) ⟨[], [], []⟩

def selected (k : Nat) (s : State) : List Nat :=
  let reserved := s.pending ++ s.guest
  let fillers := (s.top.filter (available reserved)).take (k - reserved.length)
  reserved ++ fillers

/-- The same bounded insertion operation fills the output buffer. -/
def finalize (k : Nat) (xs : List Nat) : List Nat :=
  xs.foldl (fun rows x => keep k x rows) []

def finish (k : Nat) (s : State) : List Nat :=
  finalize k (selected k s)

def preview (k : Nat) (kind : Classes) (xs : List Nat) : List Nat :=
  finish k (scan k kind xs)

theorem earlier_trans (x y z : Nat) :
    earlier x y → earlier y z → earlier x z := by
  simp only [earlier, decide_eq_true_eq]
  exact Nat.le_trans

theorem earlier_total (x y : Nat) : earlier x y || earlier y x := by
  simp only [earlier, Bool.or_eq_true, decide_eq_true_eq]
  exact Nat.le_total _ _

theorem ordered_sorted (xs : List Nat) : Sorted (ordered xs) :=
  List.pairwise_mergeSort earlier_trans earlier_total xs

theorem ordered_unique {xs ys : List Nat} (sorted : Sorted xs) (perm : xs.Perm ys) :
    xs = ordered ys := by
  refine List.Perm.eq_of_pairwise ?_ sorted (ordered_sorted ys)
    (perm.trans (List.mergeSort_perm ys earlier).symm)
  intro x y _ _ h₁ h₂
  exact Nat.le_antisymm (of_decide_eq_true h₁) (of_decide_eq_true h₂)

theorem ordered_filter (p : Nat → Bool) (xs : List Nat) :
    (ordered xs).filter p = ordered (xs.filter p) :=
  ordered_unique ((ordered_sorted xs).filter p) ((List.mergeSort_perm xs earlier).filter p)

theorem insert_merge (x : Nat) (xs : List Nat) : insert x xs = List.merge [x] xs earlier := by
  induction xs with
  | nil => simp [insert]
  | cons y ys ih => simp [insert, List.merge, ih]

/-- Merging into the first k entries cannot pull in a discarded entry. -/
theorem keep_take (x k : Nat) (xs : List Nat) :
    keep k x (xs.take k) = keep k x xs := by
  unfold keep
  induction k generalizing xs with
  | zero => simp
  | succ k ih =>
    cases xs with
    | nil => simp
    | cons y ys =>
      rw [List.take_succ_cons]
      simp only [insert]
      split
      · simp
        rw [← List.take_succ_cons, List.take_take, Nat.min_eq_left (by omega)]
      · rw [List.take_succ_cons, List.take_succ_cons, ih]

theorem keep_sorted (x k : Nat) (xs : List Nat) :
    keep k x ((ordered xs).take k) = (ordered (xs ++ [x])).take k := by
  rw [keep_take]
  unfold keep
  rw [insert_merge]
  apply congrArg (List.take k)
  apply ordered_unique (List.pairwise_merge earlier_trans earlier_total _ _
    (by simp) (ordered_sorted xs))
  exact (List.merge_perm_append earlier).trans
    (List.perm_append_comm.trans ((List.mergeSort_perm xs earlier).append (.refl _)))

theorem promote_first (x : Nat) (p : Nat → Bool) (xs : List Nat) :
    promote p x (first p (ordered xs)) = first p (ordered (xs ++ [x])) := by
  unfold first promote
  rw [ordered_filter, ordered_filter, List.filter_append]
  by_cases h : p x
  · simp [h, keep_sorted]
  · simp [h]

def prefixState (k : Nat) (kind : Classes) (xs : List Nat) : State :=
  ⟨(ordered xs).take k, first (isKind kind .pending) (ordered xs),
    first (isKind kind .guest) (ordered xs)⟩

theorem advance (x k : Nat) (kind : Classes) (xs : List Nat) :
    step k kind (prefixState k kind xs) x = prefixState k kind (xs ++ [x]) := by
  simp only [prefixState, step, keep_sorted, promote_first]

/-- Also works from every previously reached prefix, without reinitializing. -/
theorem resume (k : Nat) (kind : Classes) (xs ys : List Nat) :
    ys.foldl (step k kind) (prefixState k kind xs) = prefixState k kind (xs ++ ys) := by
  induction ys generalizing xs with
  | nil => simp
  | cons y ys ih =>
    rw [List.foldl_cons, advance, ih, List.append_assoc, List.singleton_append]

theorem scan_correct (k : Nat) (kind : Classes) (xs : List Nat) :
    scan k kind xs = prefixState k kind xs := by
  simpa [scan, prefixState, first, ordered] using resume k kind [] xs

theorem capacity (k : Nat) (kind : Classes) (xs : List Nat) :
    let s := scan k kind xs
    s.top.length ≤ k ∧ s.pending.length ≤ 1 ∧ s.guest.length ≤ 1 := by
  rw [scan_correct]
  exact ⟨List.length_take_le .., List.length_take_le .., List.length_take_le ..⟩

/-- Removing r mandatory occurrences excludes at most r distinct rows. -/
theorem enough_fillers (xs reserved : List Nat) (unique : xs.Nodup) :
    xs.length - reserved.length ≤ (xs.filter (available reserved)).length := by
  have subset : xs.filter reserved.contains ⊆ reserved := by
    intro i mem
    exact List.contains_iff_mem.mp (List.mem_filter.mp mem).2
  have bound := (List.filter_sublist.nodup unique).length_le_of_subset subset
  have total := (List.filter_append_perm reserved.contains xs).length_eq
  rw [List.length_append] at total
  unfold available
  omega

theorem truncate_fillers (k : Nat) (xs reserved : List Nat) (unique : xs.Nodup) :
    ((xs.take k).filter (available reserved)).take (k - reserved.length) =
    (xs.filter (available reserved)).take (k - reserved.length) := by
  by_cases short : xs.length ≤ k
  · rw [List.take_of_length_le short]
  · have h := enough_fillers (xs.take k) reserved unique.take
    rw [List.length_take, Nat.min_eq_left (Nat.le_of_not_ge short)] at h
    conv =>
      rhs
      rw [← List.take_append_drop k xs, List.filter_append, List.take_append_of_le_length h]

theorem finalize_prefix (k : Nat) (xs ys : List Nat) :
    ys.foldl (fun rows x => keep k x rows) ((ordered xs).take k) =
      (ordered (xs ++ ys)).take k := by
  induction ys generalizing xs with
  | nil => simp
  | cons x ys ih =>
    rw [List.foldl_cons, keep_sorted, ih, List.append_assoc, List.singleton_append]

theorem finalize_correct (k : Nat) (xs : List Nat) :
    finalize k xs = (ordered xs).take k := by
  simpa [finalize, ordered] using finalize_prefix k [] xs

theorem selected_bound (k : Nat) (hk : 2 ≤ k) (kind : Classes) (xs : List Nat) :
    (selected k (scan k kind xs)).length ≤ k := by
  obtain ⟨_, hp, hg⟩ := capacity k kind xs
  simp only [selected, List.length_take, List.length_append]
  omega

theorem output_bound (k : Nat) (kind : Classes) (xs : List Nat) :
    (preview k kind xs).length ≤ k := by
  unfold preview finish
  rw [finalize_correct]
  exact List.length_take_le ..

theorem preview_correct (k : Nat) (hk : 2 ≤ k) (kind : Classes) (xs : List Nat)
    (unique : xs.Nodup) : preview k kind xs = specification k kind xs := by
  unfold preview finish
  rw [finalize_correct, List.take_of_length_le]
  · rw [scan_correct]
    have distinct := (List.mergeSort_perm xs earlier).symm.nodup unique
    simp only [selected, prefixState, specification, champions]
    rw [truncate_fillers k (ordered xs) _ distinct]
  · rw [ordered, List.length_mergeSort]
    exact selected_bound k hk kind xs

def ordinary : Classes := fun _ => .running

theorem ordinary_result (k : Nat) (xs : List Nat) :
    specification k ordinary xs = (ordered xs).take k := by
  have noPending : (ordered xs).filter (isKind ordinary .pending) = [] := by
    simp [isKind, ordinary]
  have noGuest : (ordered xs).filter (isKind ordinary .guest) = [] := by
    simp [isKind, ordinary]
  have all : (ordered xs).filter (available []) = ordered xs :=
    List.filter_eq_self.mpr fun _ _ => rfl
  simp [specification, champions, first, noPending, noGuest, all]
  exact (ordered_unique (ordered_sorted xs).take (.refl _)).symm

/-- Without re-reading rows, a buffer from which every selected record must be drawn
    needs at least k identities in the all-running case. -/
theorem necessary_capacity (k : Nat) (xs retained : List Nat)
    (unique : xs.Nodup) (long : k ≤ xs.length)
    (complete : specification k ordinary xs ⊆ retained) : k ≤ retained.length := by
  rw [ordinary_result] at complete
  have uniqueSorted := (List.mergeSort_perm xs earlier).symm.nodup unique
  have distinct : ((ordered xs).take k).Nodup := uniqueSorted.take
  have bound := distinct.length_le_of_subset complete
  rw [List.length_take, ordered, List.length_mergeSort, Nat.min_eq_left long] at bound
  exact bound

/-- The queues have equal lengths, and differ at just the chosen position.
    No fixed position can be skipped on every input when at least one row is shown. -/
theorem each_position_can_matter (k x : Nat) (before after : List Nat)
    (absent : 0 ∉ before ++ x :: after) :
    specification (k + 1) ordinary (before ++ 0 :: after) ≠
    specification (k + 1) ordinary (before ++ x :: after) := by
  rw [ordinary_result, ordinary_result]
  have firstZero : 0 :: ordered (before ++ after) = ordered (before ++ 0 :: after) := by
    apply ordered_unique
    · apply List.Pairwise.cons _ (ordered_sorted _)
      intro i _
      simp [earlier]
    · exact ((List.mergeSort_perm (before ++ after) earlier).cons 0).trans
        List.perm_middle.symm
  rw [← firstZero, List.take_succ_cons]
  intro same
  have mem : 0 ∈ (ordered (before ++ x :: after)).take (k + 1) := same ▸ List.mem_cons_self
  exact absent (List.mem_mergeSort.mp (List.take_subset _ _ mem))

/-- The positions inspected on this particular all-running input must determine
    the answer among all equal-length, distinct-rank inputs. A fresh best rank
    witnesses that the inspection set must cover the whole list. -/
theorem inspection_lower_bound (k : Nat) (xs probes : List Nat)
    (unique : xs.Nodup) (positive : 0 ∉ xs)
    (determines : ∀ ys : List Nat, ys.Nodup → ys.length = xs.length →
      (∀ j ∈ probes, ys[j]? = xs[j]?) →
      specification (k + 1) ordinary ys = specification (k + 1) ordinary xs) :
    xs.length ≤ probes.length := by
  have cover : List.range xs.length ⊆ probes := by
    intro i hi
    have lt := List.mem_range.mp hi
    apply Classical.byContradiction
    intro missed
    have split : xs = xs.take i ++ xs[i] :: xs.drop (i + 1) := by
      simpa only [List.set_eq_take_append_cons_drop, lt, ↓reduceIte] using
        (List.set_getElem_self lt).symm
    have alt : xs.set i 0 = xs.take i ++ 0 :: xs.drop (i + 1) := by
      simp only [List.set_eq_take_append_cons_drop, lt, ↓reduceIte]
    rw [split] at unique positive
    have rest := (List.nodup_cons.mp (List.perm_middle.nodup unique)).2
    have distinct : (xs.set i 0).Nodup := by
      rw [alt]
      apply List.perm_middle.symm.nodup
      refine List.nodup_cons.mpr ⟨?_, rest⟩
      simp only [List.mem_append, List.mem_cons] at positive ⊢
      exact fun h => positive (h.imp_right Or.inr)
    have same := determines (xs.set i 0) distinct List.length_set (by
      intro j hj
      exact List.getElem?_set_ne (i := i) (j := j) (fun e => missed (e.symm ▸ hj)))
    rw [alt] at same
    exact each_position_can_matter _ _ _ _ positive
      (same.trans (congrArg (specification (k + 1) ordinary) split))
  simpa using (List.nodup_range.length_le_of_subset cover)

def comparisons (x : Nat) : List Nat → Nat
  | [] => 0
  | y :: ys => if earlier x y then 1 else 1 + comparisons x ys

theorem comparisons_le (x : Nat) (xs : List Nat) : comparisons x xs ≤ xs.length := by
  induction xs with
  | nil => simp [comparisons]
  | cons y ys ih => simp only [comparisons, List.length_cons]; split <;> omega

def stepCost (kind : Classes) (s : State) (x : Nat) : Nat :=
  comparisons x s.top + match kind x with
    | .running => 0
    | .pending => comparisons x s.pending
    | .guest => comparisons x s.guest

def scanCost (k : Nat) (kind : Classes) (s : State) : List Nat → Nat
  | [] => 0
  | x :: xs => stepCost kind s x + scanCost k kind (step k kind s x) xs

theorem scan_cost_le (k : Nat) (kind : Classes) (xs ys : List Nat) :
    scanCost k kind (scan k kind xs) ys ≤ (k + 1) * ys.length := by
  induction ys generalizing xs with
  | nil => simp [scanCost]
  | cons y ys ih =>
    have next : step k kind (scan k kind xs) y = scan k kind (xs ++ [y]) := by
      simp only [scan, List.foldl_append, List.foldl_cons, List.foldl_nil]
    have one : stepCost kind (scan k kind xs) y ≤ k + 1 := by
      obtain ⟨ht, hp, hg⟩ := capacity k kind xs
      have htop := Nat.le_trans (comparisons_le y _) ht
      have hpend := Nat.le_trans (comparisons_le y _) hp
      have hguest := Nat.le_trans (comparisons_le y _) hg
      unfold stepCost
      split <;> omega
    rw [scanCost, next, List.length_cons, Nat.mul_succ, Nat.add_comm]
    exact Nat.add_le_add (ih _) one

def outputCost (k : Nat) (rows : List Nat) : List Nat → Nat
  | [] => 0
  | x :: xs => comparisons x rows + outputCost k (keep k x rows) xs

theorem output_cost_le (k : Nat) (xs rows : List Nat) (h : rows.length ≤ k) :
    outputCost k rows xs ≤ k * xs.length := by
  induction xs generalizing rows with
  | nil => simp [outputCost]
  | cons x xs ih =>
    rw [outputCost, List.length_cons, Nat.mul_succ, Nat.add_comm]
    exact Nat.add_le_add (ih _ (List.length_take_le ..)) (Nat.le_trans (comparisons_le x _) h)

/-- Counts calls to the rank comparator, excluding ID parsing and copying. -/
theorem panel_comparison_bound (kind : Classes) (xs : List Nat) :
    scanCost 5 kind ⟨[], [], []⟩ xs + outputCost 5 [] (selected 5 (scan 5 kind xs))
      ≤ 6 * xs.length + 25 := by
  apply Nat.add_le_add (scan_cost_le 5 kind [] xs)
  exact Nat.le_trans (output_cost_le 5 _ [] (by decide))
    (Nat.mul_le_mul_left 5 (selected_bound 5 (by decide) kind xs))

def sampleKind : Classes
  | 6 => .pending
  | 7 => .guest
  | _ => .running

/-- Both required occurrences lie outside the first five of this shuffled input. -/
theorem displaced_champions :
    preview 5 sampleKind [7, 4, 0, 6, 1, 3, 5, 2] = [0, 1, 2, 6, 7] := by
  decide

/-- When both required occurrences are already visible, row five is essential. -/
theorem four_slots_can_lose_a_filler :
    let kind : Classes := fun i => if i = 0 then .pending else if i = 1 then .guest else .running
    let xs := [4, 2, 0, 1, 3]
    finish 5 (scan 4 kind xs) ≠ specification 5 kind xs := by
  dsimp only
  rw [← preview_correct 5 (by decide) _ _ (by decide)]
  decide

end
end PanelSelection
