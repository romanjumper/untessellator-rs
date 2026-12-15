# RFC 0002: Tolerance per kind, learned while exploring

- Status: early draft. Its open issues (section 4) are to be resolved before the design is final.
- Depends on: [RFC 0001](0001-superposition-exploring.md) (hypotheses, bins, births, the winner).
- Touches: `painting.rs` (`calibrate`, `explore_cloud`, `Game::seed`, `Fill`, `Region`), `pipeline.rs` (step 2),
  `mesh.rs` (`on_rel`, `exact`), `tests/common/hints.rs` (the recorded tolerance), the baselines' `tol_rel` column

## 1. Motivation

Today the **tolerance game** (`calibrate`, step 2 of the pipeline) runs before painting:

- It seeds `TRIAL_SEEDS` (10) trial regions spread over the mesh, and explores each on the `TRIAL_REACH` (96)
  facets nearest its seed.
- Each round it widens the point tolerance (`mesh.on_rel`) and the face tolerance's floor (`Settings::face_floor`)
  together by `TRIAL_STEP` (1.5).
- It keeps the wider tolerances while more than half of the regions hold at least `TRIAL_GAIN` (1.1) × their area
  (a ratio: area after ≥ 1.1 × area before).
- It stops after `tol_rounds` (20) rounds, or at `MAX_TOL` (1e-2) × the diagonal.

Its limits:

- **One tolerance for every kind.** Planes already needed their own, from plane detection (step 4.1,
  `take_planes`).
- **The trial explorings are thrown away.** Painting explores the same places again.
- **It over-widens exact meshes.** On 00000183_000 it widens 4×.

## 2. Idea

Each kind learns its own tolerance from the painting's walks:

- While a kind's tolerance isn't settled, a birth of that kind (RFC 0001, 4.4) spawns a **family**: the same surface
  held at a **ladder** of tolerances, one **rung** per step.
- Each family resolves to a rung by the game's rule, and votes for it.
- Once a kind's votes agree, its tolerance is settled and stored. Later births of that kind spawn at it alone.

## 3. Sketch

- **Rungs.** Rung k holds at `base × TRIAL_STEP^k`, with the face floor scaled the same, as the game does. Rung 0 is
  born with the family. Rung k + 1 is born only once rung k has gained `TRIAL_GAIN` × rung k − 1's piece, so the
  ladder climbs while widening pays, up to `tol_rounds` rungs and `MAX_TOL`, as the game does.
- **Base.** The bends' tolerance (step 1). For planes, the planes' tolerance from plane detection.
- **A family's verdict:** the widest rung reached by gains.
- **Settling:** families whose piece reached `SETTLE_FACETS` facets vote, weighted by area. After `SETTLE_VOTES`
  votes, the kind's tolerance is the area-weighted median.
- **Given tolerances:** a tolerance the caller gives (`Options::tol`, a `tol=` hint) settles every kind at it from the
  start (but see issue 4.5 for planes).

## 4. Open issues, each with a candidate solution

These were raised in review. Each must be settled, and given a test, before implementation starts.

### 4.1 Families and the hypothesis slots

- **Problem:** families crowd out RFC 0001's slot limit.
  - Four rungs fill `MAX_HYPS`.
  - "Smallest piece first" pruning removes the narrowest rungs, which biases toward widening.
  - An unresolved wide rung can dominate another hypothesis before its family resolves.
- **Candidate:**
  - a family counts as one slot;
  - pruning never ends a sibling, since the family's verdict decides between them;
  - only the narrowest live rung of a family may dominate other hypotheses until the family resolves.

### 4.2 The ladder is not the game

- **Problem:** the game explores afresh at each tolerance, so the kind, the surface and the walk's step floor can
  change. Siblings share one fit and one walk.
- **Problem:** the game takes a majority over at least 10 regions; a family votes for one face.
- **Problem:** a tangent neighbour (a fillet running into a plane, under `BEND_MAX`) leaks into wider rungs, and no
  rule guards against it. A crease rule would only stop sharp neighbours, and the walk never joins across those
  anyway.
- **Candidate:**
  - measure each rung's gain by a bounded side growth from its piece (`grow_held` at the rung's tolerance), not on
    the shared walk;
  - count only gains through facets alike their neighbours (the likeness barrier, `EXPLORE_ALIKE`) to guard tangent
    leaks;
  - settle on several votes (`SETTLE_VOTES`) to match the game's majority.

### 4.3 The face tolerance and what `mesh.exact()` means

- **Problem:** the game widens the face floor with the point tolerance. With only a point tolerance per hypothesis,
  `lies_along` fails on noisy meshes and no rung ever gains.
- **Problem:** the proof checks depend on the tolerance:
  - `profile_seen`, `tube_told` and `tube_even` use `apart = SHORT_REACH × mesh.exact()`;
  - `flat_pieces` (behind `arcs_seen`) and `uncut` use `mesh.exact()`;
  - the walk's step floor uses it too.

  Without `calibrate`, `mesh.exact()` falls to the bends' tolerance. On noisy meshes proofs then pass too easily (noise
  reads as distinct profile points) and flat pieces break up.
- **Problem:** after painting, every user of `mesh.exact()` would become stricter: claims (`CLAIM_MARGIN`,
  compactness), `merge_neighbours`, `settle_borders`, `seed_unpainted`, the scores and the measurement verdict
  (`on_rel`). Fewer merges and moves mean longer outlines and more turns, which needs approval.
- **Candidate:**
  - every rung carries both a point and a face tolerance;
  - `Region` gains its own face tolerance next to its point tolerance;
  - the proof checks take the hypothesis's tolerance, not `mesh.exact()`;
  - `mesh.on_rel` is set, after the first kinds settle, to the area-weighted median of the settled tolerances, so
    the stages after exploring keep one mesh tolerance near today's.
  - Every caller of `mesh.exact()` is listed and checked against this.

### 4.4 Settling and order

- **Problem:** seeds go most curved first (`seed_curvature`). Small fillets seldom reach `SETTLE_FACETS`, so rare
  kinds and coarse meshes never settle and families last the whole run.
- **Problem:** a tolerance learned in walk order conflicts with RFC 0001's test that the result must not depend on
  which face the walk starts from.
- **Candidate:**
  - lower `SETTLE_FACETS` for curved kinds (a share of the part's facets rather than a count);
  - a kind that never settles falls back to the base, as a kind with no data;
  - the order test is scoped to settled tolerances; a separate test checks that the settled value doesn't move by
    more than a rung under a different seed order.

### 4.5 Planes

- **Problem:** `take_planes` runs first and takes most planes at its own tolerance, so plane votes come only from
  leftovers (small planes, strips, planes detection missed).
- **Problem:** the planes' tolerance is already 5× the largest plane's farthest corner, so a ladder on top reaches
  about 17×.
- **Problem:** with no planes detected, the base is the point tolerance.
- **Problem:** "a given tolerance settles every kind" would also override the planes' tolerance, which a `tol=` hint
  does not do today. Hinted parts would change.
- **Candidate:** planes are settled from the start at plane detection's tolerance, with no families; a plane family
  only where no plane was detected. A `tol=` hint keeps today's meaning: the point tolerance only.

### 4.6 The test harness and replay

- **Problem:** the regression and extended sets replay one recorded tolerance (`tests/common/hints.rs`, the `tol_rel`
  column). Replaying a per-kind table settles every kind from the start, so families never run in the gate, only in
  `UPDATE_BASELINE` runs.
- **Problem:** a live run resolves its first walks at their own rungs, so the output replayed differs from the output
  live. Today they match, because `calibrate` returns one value before painting.
- **Candidate:**
  - record, per part, each settled kind and the walk index at which it settled;
  - replay runs families live until that walk, then settles the kind at the recorded value, so replayed and live
    output match;
  - `tol_rel` becomes a per-kind list. The baseline schema changes once, as its own commit.

### 4.7 After exploring

- **Problem:** `better_kind` and `simplify_kinds` keep a region's old tolerance when they change its kind (a plane
  held at a cylinder's rung). `Fill::merge` keeps region i's. Claims favour regions held at wider tolerances.
- **Candidate:**
  - a change of kind takes the new kind's settled tolerance, and is refused if the region's facets don't hold at it;
  - a merge takes the tighter of the two tolerances, and is refused if either side's facets don't hold at it;
  - claims compare a facet's distance in units of each region's own tolerance (as `Score` does), so a wider region
    has no advantage.

### 4.8 `tol_rounds`, `--tol-rounds` and shadow mode

- **Problem:** `Settings::tol_rounds` and the CLI's `--tol-rounds` would have no meaning.
- **Problem:** running families alongside `calibrate` (plan step 1) changes output, since wider rungs join facets,
  dominate and take slots.
- **Candidate:**
  - `tol_rounds` becomes the most rungs a ladder climbs (0: no families, every kind at its base);
  - step 1 runs families in **shadow**: rungs are evaluated with `holds` and their verdicts recorded, but they join
    nothing, dominate nothing and take no slot. Output is unchanged, and the shadow verdicts are compared with
    `calibrate`'s.

## 5. Questions

These were left open by the author; the leanings are recorded.

1. **Reopening:** may later families reopen a settled tolerance when they keep voting another rung? *Leaning: likely
   yes.* Candidate:
   - every `RECHECK_EVERY`-th birth of a settled kind on a large orphan piece still spawns a family;
   - a median moving by a whole rung reopens the kind;
   - regions already taken keep their tolerance.
2. **Mixed faceting:** faces of one kind meshed differently have no single tolerance for the kind. *Leaning: not
   now.* Settled per kind only; a finer key (per kind and faceting) is left for a later refactor, if the sets show
   parts that need it.

## 6. Plan (after the issues are settled; RFC 0001 done first)

1. **Shadow families** (4.8) alongside `calibrate`. Output unchanged; the shadow verdicts are reported against the
   game's tolerance, part by part.
2. **Families live,** with the ladder based on the game's tolerance. An output change, measured.
3. **Face tolerance per region**, and the proof checks on the hypothesis's tolerance (4.3).
4. **`calibrate` replaced:** the ladder based on the bends' tolerance, `mesh.on_rel` set from the settled kinds
   (4.3), and the replay (4.6). A trade-off needing approval, not just an intended change.
5. **Tune** `SETTLE_FACETS`, `SETTLE_VOTES` and the rung rules against the suite and the sets.

## 7. Tests

`shapes.rs` gains noise: each vertex moved off its surface by a set amount, deterministic by its index.

- An exact mesh settles every kind at its base, with no widening.
- A mesh with noise of known size settles near it, never past the next rung.
- Two kinds with different noise settle apart.
- A rung reaching into a tangent neighbour is refused (4.2).
- A given tolerance is used as it is, with no families spawned.
- Shadow mode leaves the output unchanged.

## 8. Constants (starting values)

| Name | Exists | Start | Meaning |
|---|---|---|---|
| `TRIAL_STEP` | yes | 1.5 | the step between rungs (the game's) |
| `TRIAL_GAIN` | yes | 1.1 | the area ratio a wider rung must earn (the game's) |
| `tol_rounds` | yes (`Settings`) | 20 | the most rungs a ladder climbs |
| `MAX_TOL` | yes | 1e-2 × the diagonal | the widest any rung may be |
| `SETTLE_FACETS` | new | 96 (`TRIAL_REACH`) | the least piece whose verdict votes (see 4.4) |
| `SETTLE_VOTES` | new | 5 | votes that settle a kind |
| `RECHECK_EVERY` | new, if question 1 is adopted | 8 | births of a settled kind between rechecks |
