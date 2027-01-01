# RFC 0003: The fit's uncertainty, from its points' number and spread along the curvature

- Since 2026-12-15 each hypothesis grows a region of its own ([RFC 0001](0001-explorer-ng.md) 4.13): no region is
  retested after a refit (its neighbours are gathered again on the new surface), and no refit rounds end the walk (a
  starved hypothesis with facets its fit has not seen is fitted again at the next checkpoint).
- Status: implemented (2026-12-15), steps 1 to 3 of section 9, with the candidates of section 7 (7.4: `reach` an
  argument of `fit_region_why`). `fit_ng::{Uncertainty, uncertainty_of, HALVING}`; the walk's `DEV_TRUST`,
  `DEV_FIXED`, `REFIT_SHARE`, `Walk::hold_limit`, `Walk::miss` and `refit`. A fit made on a cloud takes its
  uncertainty on every facet given, not only those fitted on. Tests: `tests/explore/uncertainty.rs` (section 8's),
  the trace tests of `ExploreMissed`'s limit and of refits as facets ask. A first version widened the holds limit
  (SHORT_REACH × (1 + U)) for every holds test and refitted on stretching or U halving: 33 and 26 misreads where the
  walk had 30 and 25 (later births off, on); replaced by section 4's.
- Since 2026-12-16 there is no U: the level is read from the places and their arc (3.6). Where the rest of this text says
  U, it tells how it was and what the level's thresholds come from; `Uncertainty` and `uncertainty_of` are `fit_ng::Seen`
  and `seen_in` now.
- Depends on: nothing. Its user is the NG walk ([RFC 0001](0001-explorer-ng.md)): the hold
  test's limit (4.2) and when to refit (4.5).
- Touches: `fit_ng.rs` (`Fit`, a new `Uncertainty` and `uncertainty_of`), `painting/explore_ng.rs`
  (`holds`, refit scheduling), `steps.rs` (`ExploreBin`, `ExploreMissed`), the debugger (`web/wasm/src/debug.rs`,
  `web/debugger.js`), `tests/fits.rs`, `tests/explore/`.

## 1. Motivation

A fit reports which surface and how far its points lie from it (`Fit::residual`). It doesn't report **how well its
points determine it**. That depends on how many points there are and how they are spread, and the residual shows
neither:

- A cylinder fitted on the few facets a walk starts with has its vertices at only 3 or 4 places round its axis.
  Any 3 points lie on some circle, so the radius and axis it gives are a guess that its own points can't check.
  Its residual is still near 0.
- The same cylinder on 15 places spread evenly round its axis is pinned down. Its residual is near 0 as well.

The walk treats both alike. A facet's corners must lie within the same `SHORT_REACH` × the kind's tolerance of
either surface. On the guess, that limit is too tight: facets of the true surface lie off the guess beyond it and
are left out of the bin (the trace's `Missed::Corner`). Refits are scheduled by how many times the bin has grown
(`REFIT_GROWTH`, `PROVE_GROWTH`), not by whether the new facets tell the fit anything it didn't know.

## 2. Idea

Each fit reports an **uncertainty U**, from 1 (its points barely fix it) to 0 (fixed beyond doubt). U comes from
the **effective count of places its points take along the surface's curvature**: round the axis for a cylinder or
a cone, round the tube for a torus.

- **Number:** each place past those that fix the profile circle whatever it is (3) checks the fit, and U falls with
  each check.
- **Spread:** places bunched together are worth fewer than the same number spread evenly, so an uneven spread
  raises U.

The walk then holds a facet joining a hypothesis to a limit from the hypothesis's own deviation, the wider the
larger U, and refits it as soon as a facet joins far enough off it, the sooner the larger U.

The shape the formula aims for (estimates, not targets to tune to):

| places along the curvature | U |
|---|---|
| 3 or 4 (a walk's start), or unevenly spread | 1.0 |
| 5, evenly spread | 0.5 |
| 7 or more, evenly spread | 0.2–0.3 |
| above 15 | near 0 |

## 3. The formula

### 3.1 The places along the curvature

Each kind has its **curvature coordinate**, an angle:

| kind | coordinate | its points fixed by (k) | merged within |
|---|---|---|---|
| cylinder | angle round the axis | 3 (a circle) | arc length ≤ reach (the angle × the radius) |
| cone | angle round the axis | 3 (a circle) | arc length ≤ reach (× the radius at the vertex's height) |
| torus | angle round the axis, and angle round the tube: two counts | 3 each | arc length ≤ reach (× the major radius at the vertex, × the minor) |
| sphere | angle along the patch's longest direction through the centre | 3 | arc length ≤ reach (× the radius) |
| plane | position across its thinner in-plane direction | 2 (a line's tilt) | distance ≤ reach |

1. Take each distinct vertex of the facets fitted on to its coordinate.
2. Sort the coordinates and merge those closer than the merge length into one **place**, at their mean. Vertices
   along one ruling of a cylinder are one place; vertices closer than the tolerance add nothing new.
   The merge length is the larger of `reach` and `PLACE_SHARE` (0.5) × the faceting's step along the coordinate
   (the median facet's span along it): a sphere's (or a torus's) rows of vertices do not line up exactly with the
   direction measured along, and vertices the faceting tells no step between are one place, not one each (without
   it a dozen facets of a sphere, 2 rows by 3, counted 12 places and U = 0.11 instead of 4 places and U = 1).
   `reach` is the limit the walk holds the kind to at U = 0 (`SHORT_REACH` × the kind's tolerance), given by the
   caller (4.1).

A patch round the whole circle (no gap wider than the rest at the ends) is taken as circular: its gaps wrap round,
and it has no ends.

### 3.2 The effective count

Each place gets a **cell**: the half gaps on either side of it. A place at an end takes its one neighbour's gap for
its missing side, so evenly spread places get equal cells. The effective count is the Kish count of the cells:

```
n_eff = (Σ cell)² / Σ cell²
```

- **n places evenly spread:** every cell is equal, so n_eff = n.
- **Bunched places:** small cells beside large ones, so n_eff < n. For example, 5 places at 0, 1, 2, 3, 6 have
  cells 1, 1, 1, 2, 3, so n_eff = 64 / 16 = 4.
- **4 places bunched, one far away:** 0, 0.1, 0.2, 0.3, 4 give n_eff ≈ 2.

n_eff doesn't depend on the scale of the coordinate, so angles serve directly. It changes smoothly as a place is
added or moves, so there are no steps.

### 3.3 The uncertainty

```
U = 1 / max(1, n_eff − k)
```

Here `n_eff − k` is the number of **checks**: the places past those that fix the curve whatever it is. U is the
inverse of the checks, capped at 1:

| n_eff | 3 | 4 | 5 | 6 | 7 | 10 | 15 | 30 |
|---|---|---|---|---|---|---|---|---|
| U | 1 | 1 | 0.5 | 0.33 | 0.25 | 0.14 | 0.08 | 0.04 |

- **A torus:** the larger of its two U, from round the axis and round the tube. A fillet's patch can go far round
  the axis while it crosses its tube on few places, and the tube is what is in doubt.
- **A plane:** its own count, with k = 2. A plane's tolerance is set apart (plane detection), so U widens it only
  for patches thin across.

No numbers are hard-coded. U follows from k (a property of the curve), the formula, and `reach` (the caller's
tolerance). If the halving should come faster or slower, the formula has a single place to change: `HALVING`, in
the generalized form `U = min(1, HALVING / (n_eff − k))`, taken as 1 for n_eff ≤ k. `HALVING` is 1 above.

### 3.3b A plane

A plane has no curvature to count places along. Its U goes by its facets: one facet 1, or 0.5 when it has a
right-angled corner (a face's rectangle split in two: one facet of a quad already tells its face's edges); on n
facets that over n. Once a corner lies off it past the diagonal's tolerance (`PREFLIGHT_DEV` × the diagonal), 0.4
whatever their number: no exact plane (a near-flat curve's facets, or a rough face's). Its U falls fast (under 0.1
from 6 facets with a right-angled corner, 11 without), so a plane's following soon
goes by its surface, hardly by likeness (4.3). Whole set: 23/170 -> 23/134 misreads (36 walks on a cup's flat bottom read).

### 3.3a A short arc

Points along a curvature spanning a short arc fix its radius poorly however many they are: the arc's sagitta, the
radius's only witness, goes as the arc's square. An open arc (not round the whole circle) floors U by its span
(`ARC_FLOORS`): under 1° at least 0.6, under 5° at least 0.4, under 10° at least 0.2. A torus takes it on each of its
two counts, a sphere along its longest direction; a plane has no arc.

### 3.4 What the fit carries

```rust
pub struct Fit {
    // ...as today, plus:
    pub uncertainty: Uncertainty,
}

/// How well a fit's points fix its surface along its curvature (RFC 0003).
pub struct Uncertainty {
    /// From 1 (the points barely fix it) to 0: 1 / max(1, n_eff − k), the larger of a torus's two.
    pub u: f64,
    /// The effective count of places along the curvature (a torus's: the one giving u).
    pub n_eff: f64,
    /// The places before the Kish count: how many distinct positions the points take.
    pub places: usize,
}

/// The uncertainty of `surface` on the facets `tris`: computed by the fit on its own facets, and by the walk on a
/// bin it has grown since.
pub fn uncertainty_of(surface: &Surface, tris: &[usize], mesh: &Mesh, reach: f64, watch: &Watch) -> Uncertainty;
```

`fit_region_why` takes `reach` from its caller (7.4) and fills `uncertainty` for the surface it returns, once,
whichever start found it.

**Cost:** one pass over the distinct vertices (an angle each), a sort and one pass over the places:
O(n log n), where the fit itself refines several starts with up to 100 LM steps each. Every loop is counted to the
watch, nothing panics, and it builds for WebAssembly.

### 3.5 Levels, a rule for each kind (2026-12-16)

U says how many places fix the curve, the same for every kind; what few places mean is each kind's own. One limit on U for
all (0.5, unless proven) refused the hypothesis least off per facet in 733 of 6830 walks, most of them a cylinder on two or
three rows of facets, left to planes. So `certainty.rs` turns the evidence into a level, by a function for each kind, and the
walk decides by the level whether the kind is settled, and the hold limit (4.1); until 2026-12-17 also who wins (likely ones,
else possible ones, never a very unlikely one) and whether the winner is clear: since, all compete alike, by their score.

| on too few places (U over 0.5) | level |
|---|---|
| plane, cone | possible |
| cylinder | possible; on three places unevenly spaced and not proven, very unlikely: any three rulings lie on one |
| sphere, torus | possible if proven, else very unlikely; a proven torus whose places fix it round its axis, likely (2026-12-17): its tube is cut in few steps where it is a small rounding |

U at most 0.1 is highly likely and at most 0.5 likely, for every kind. Measured on the 39 parts: 6833 groups before, 6256 with the
levels, 6510 with the cylinder's rule on three places, without which a narrow strip and the first of a fillet beside it read
as one cylinder.

### 3.6 The level without U (2026-12-16)

U was a count rescaled, and the walk decided by the level made of it. So the fitter tells only what the points show
(`fit_ng::Seen`) and `certainty.rs` makes the level of that at once, with the thresholds U had:

| level | a curve's effective places, on an arc of at least | a plane's facets (one with a right angle: each counts for two) |
|---|---|---|
| highly likely | 13, 10 degrees | 10 |
| likely | 5, 1 degree | 2 facets, a right angle or not; however many, with a corner off it past the diagonal's tolerance |
| else | 3.5's table | possible |

A torus takes the lower level of its two ways. Every output of the 324 public parts was the same.

Places round the axis say nothing of a cone's slope: a cylinder's facets fix a cone of a hundredth of a degree just as well.
So a cone is possible at most unless its **taper** is at least 3: how much its radius changes over its facets, in how far
their farthest corner lies off it (the mesh's tolerance at least).

The walk's first hypothesis is the seed's own plane, on the seed alone, before any other facet is scouted. A curve's facets are
flat by twos, so two may as well be a curve's; a plane is likely on them all the same (2026-12-17), only possible on one.

Two uses of U itself were left. Of two births of a kind the likelier stays, on a tie the first (since 2027-01-01 where it holds the
second's facets too; RFC 0001, 4). In following's order (4.3)
U gave way to a weight by the level (`unlike_weight`). Measured with the NG pipeline on those parts:

| weight: highly likely, likely, below | turns | perimeter / diagonal | area on its surface | parts moved |
|---|---|---|---|---|
| U | 5916 | 4544.9 | 99.667% | |
| U, births by the level | 5904 | 4544.7 | 99.646% | 13 |
| 0.1, 0.5, 1 (as it is) | 5904 | 4543.0 | 99.649% | 37 |
| 0.05, 0.25, 1 | 5882 | 4541.5 | 99.601% | 35 |
| 0, 0.25, 1 | 5878 | 4541.9 | 99.572% | 35 |
| 0, 0, 1 | 5878 | 4543.7 | 99.591% | 40 |
| 1, 1, 1 | 5953 | 4545.7 | 99.652% | 42 |

## 4. How the walk uses it

### 4.1 The hold limit (the hold test)

A facet tested against a hypothesis (as it joins, in following, and as the bin is rebuilt after a refit) is held
to the hypothesis's **hold limit**:

```
limit = min(round's cap, HOLD_TIMES × 2^forks × max(dev, tol))        HOLD_TIMES = 1.1
```

The same for every level: a hypothesis takes the few facets that nearly fit and is fitted again before it goes farther, and
only a fork goes on with a wider limit. With nothing left within the limit it is fitted again if any joined since its last
fit, and is finished only when that brings none.

`dev` is the hypothesis's deviation: the farthest corner of the facets its fit was made on from its surface. It is
at least the kind's tolerance, since an exact tessellation's corners lie on the surface to its rounding. A plane's
is at least the diagonal's tolerance (`PREFLIGHT_DEV` × the diagonal, the flat face's bar elsewhere): an exact
plane's facets lie on it to their rounding, and a zero deviation is no measure of what it may hold (the trace's
`far` keeps the measured one).

*Before 2026-12-17 the times went by the level (1.5 for a likely one, 30 for one only possible, never under `SHORT_REACH` × tol), and a
hypothesis was finished without a last fit.* The NG pipeline on the 324 public parts, with both as they were, with the fit before finishing
and 1.1 in the place of 1.5 and 30, and as it is:

| | turns | perimeter / diagonal | misplaced borders | area on its surface | on its true kind (123 parts) | CPU |
|---|---|---|---|---|---|---|
| before | 5806 | 4547.5 | 8261 | 99.713% | 98.744% | |
| 1.1, never under 2.5 × tol | 5746 | 4538.9 | 8312 | 99.793% | 98.706% | +10% |
| **as it is** | 5318 | 4556.6 | 4582 | 99.685% | 98.904% | +20% |

*Before 2026-12-16 the times followed U: 1.5 × e^(4.667 (U − 0.1)), from 1.5 at U = 0.1 to 9.7 at 0.5 and 100 at 1.* By level,
measured with the NG pipeline on 39 parts (likely, possible):

| | parts ≥ 99.5% on their surface | mean | fillets read as tori, of 1152 |
|---|---|---|---|
| by U | 29 | 98.6% | 734 |
| 10, 100 | 27 | 98.3% | 738 |
| 4, 30 and 4, 100 | 28 | 98.5% | 737 |
| 2.5, 30 | 32 | 98.5% | |
| **1.5, 30** | 32 | 99.1% | 737 |
| 1.5, 10 | 32 | 99.0% | 685 |

**It never widens.** `dev` is measured on facets the limit let in, so a limit following it up would feed itself: at
U = 1 a facet let in at 50 × dev raises `dev` at the refit, and the next limit is 100 × that (an exact torus's limit
widened 64 times in one refit). A hypothesis's limit is therefore at most the one its last fit was taken under
(`Hypothesis::cap`), and a refit is taken only if the new surface holds the bin within that limit too. A fork
([RFC 0001](0001-explorer-ng.md) 4.13) is the one exception: twice its finished parent's, up to the round's.

**A most.** Never past `LIMIT_DIAG` (30) × the diagonal's tolerance, 3e-4 × the diagonal. Without a most,
an unsure hypothesis (× 100 at U = 1) took in the faces beside its own. Measured: no limit, 300 and 100 give 25 misreads on
the whole set and 637 of 1152 tori on generated fillets; 30, 10, 5 and 2.5 give 25 and 672. 30 is the loosest that
gains, leaving rough faceting its room. A refit is taken only with every facet within the limit, so no fit deviates
past the most either. Both the corner test and `lies_along`'s `tol` take the limit. The other
holds tests stay at `SHORT_REACH` × tol: the fit's own facets (a fit is taken only if every facet it was fitted on
holds it), the duplicate test of births and domination. `Missed` keeps its number in the kind's tolerances, and
`ExploreMissed` adds the limit in the same units.

### 4.1b U measured as the bin grows

A hypothesis's U is its own, not its last fit's: in following, each time its bin has grown `MEASURE_GROWTH` (1.125)
times since it last was, it is measured again (`uncertainty_of`, the formula of section 3) on the whole bin and the
surface as they are. No fit is made and the surface stays. So the hold limit, the order of following (4.3) and
the refit threshold (4.2) all follow the facets joined at once:

- **Few facets:** measured with every one (to 8). **Many:** ever more rarely, so all the measuring of a bin is a small
  multiple of it. Once it is highly likely, nothing would change and
  it is measured no more until its next fit.
- **The limit tightens, never widens,** should U rise as places bunch.
- **Candidates** gathered under a wider limit are tested again as they are taken.
- **A facet let in earlier** may lie past the refit threshold as it is now: the farthest joined since the last fit is
  kept and asks the refit then.

Before, U changed only with a refit, so one was forced at a checkpoint whenever the bin's own U was half the fit's or
less (`SETTLE_SHARE`). That rule is gone: with it or without, the whole-set tests read the same.

### 4.2 Refit necessity

*Replaced (2026-12-16): a hypothesis is fitted again each time its bin doubles (`REFIT_GROWTH`), and at each fork
([RFC 0001](0001-explorer-ng.md) 4.13). What follows is the rule as it was.*

A facet joining a bin `min(REFIT_SHARE, 1 − U)` × the limit or farther off the surface has the hypothesis fitted
again at once, after the join (in following, before its growth goes on, from its bin's start). `REFIT_SHARE`
= 0.5:

| U | refit when a facet joins |
|---|---|
| 1 | any (every facet) |
| 0.5 or less | at half the limit or more |

This replaces `REFIT_GROWTH`. The refit's surface, U and deviation set the new limit, and the region is tested
against it again (`retest`): facets held only by the old limit leave the bin, each traced with why
(`ExploreMissed`). A refit refused keeps the hypothesis as it was, until the next facet asks again.

Each hypothesis counts the facets its bin gained since its last refit (`fresh`: joins, and facets taken in as the
region is tested against a refit). Where the walk would end (no frontier and no soft barrier to cross, or idle), each
open hypothesis with any is fitted again, the region tested against it and the soft barriers it now holds reopened,
and the walk goes on; at most `END_ROUNDS` (8) such rounds, a bound for refits that keep moving a bin's edge.

### 4.3 U and the order of following

U weighs likeness in following's order ([RFC 0001](0001-explorer-ng.md) 4.13): `cost = corner off / hold limit + U ×
(1 − likeness)`, the least first. It takes the place of trust (a hypothesis under U 0.1 stepping by its test alone, any
other by likeness), a switch where this is gradual.

### 4.4 What stays

Proof (`profile_seen`, `arcs_seen`), births, domination and the winner don't change in this RFC. U could later
stand in for the proof's counts (7.5), but that would be a separate change.

### 4.5 Measured (2026-12-15)

The ignored whole-set tests (`ng.rs`), misreads and CPU (user) seconds:

| later births | split, flipped or noisy curves | joined faces from every seed | CPU |
|---|---|---|---|
| off, before | 30 | 141 | 5.15 |
| off, with 4.1 and 4.2 | 21 | 141 | 6.29 |
| on, before | 25 | 1 | 17.91 |
| on, with 4.1 and 4.2 | 17 | 1 | 19.59 |

The limit never widening (4.1), the same tests after the walk's later changes: 23 -> 21 and 119 -> 105 with later
births off, 19 -> 17 and 59 -> 59 with them on; no walk read before misread after, the CPU the same.

With later births on: two sphere bands and three torus walks read whole now; two torus walks read worse (a plane
on 1 or 2 facets where a torus on 91 or 123 of 144 was).

## 5. Observability

- `ExploreBin` (also recorded after each measuring) carries the hypothesis's level, places, n_eff and their arc now, its fit's deviation, its hold limit,
  and whether a refit is due.
- `ExploreMissed` carries the limit the facet was held to.
- `ExploreFit`'s `far` is the fit's deviation in tolerances.
- The NG window has the level and the effective places as columns. The hypothesis's stats show its places, n_eff, arc, a cone's taper, its deviation, limit and the
  share of it a joining facet asks a refit at.

## 6. Alternatives considered

- **Covariance from the fit's Jacobian.** LM's derivatives at the solution give the parameters' covariance and,
  from it, the spread of the surface at any point. It is principled, and it grows away from the support. But it
  needs a noise level: CAD vertices lie on the surface to their rounding, so any small fit reads as certain unless
  a tolerance is taken as the noise, and the result is hard to read as one number. U is what the walk needs to set
  one limit. The covariance could later shape the limit by distance from the support (7.6).
- **Counts alone** (the proof's `PROFILE_POINTS`): blind to the spread. 5 places bunched would count the same as
  5 spread.
- **The largest gap alone** (n_eff = 1 + span / largest gap): it ignores every gap but one. It jumps as places are
  added, where Kish's count changes smoothly.

## 7. Open issues, each with a candidate solution

### 7.1 The span of the arc

U ignores how wide an arc the places span: 7 places over 10° count as 7 places over 90°. On a tessellation, places
along the curvature are spaced by its faceting's step, so their count already measures the span in steps. A part
faceted finely over a narrow arc (a small fillet in many steps) is the exception. *Candidate:* leave the span out
until the trace shows a case where it matters.

### 7.2 Where the doubt lies

U is one number for the whole fit, so the limit is the same next to the support and far from it. A guess is surer
next to its points. *Candidate:* uniform first, as it is today. If 7.6's covariance is added later, scale the
widening by distance.

### 7.3 The sphere's direction and the plane's

A sphere patch has no one curvature direction. *Candidate:* its longest direction through the centre, the
direction a strip runs along. A plane's doubt is its tilt across a thin patch. *Candidate:* its thinner in-plane
direction, with k = 2. Both are checked by the tests below before they are used.

### 7.4 Who gives `reach`

`fit_ng` doesn't know the walk's tolerances: a plane's comes from plane detection. *Candidate:* `fit_region_why`
gains a `reach` argument. Its existing callers pass `SHORT_REACH × mesh.exact()`; the walk passes its own per kind.

### 7.5 The proof's counts

`PROFILE_POINTS` (4 places on the profile) is a count without spread, and `arcs_seen` asks for the faceting's step
twice. *Candidate:* later, a proof by `U ≤ PROOF_U`, run first beside today's checks to compare them on the
whole-set tests.

### 7.6 The covariance as a second step

See 6. *Candidate:* only if 7.2 shows the uniform limit is wrong next to or far from the support.

## 8. Tests

| test | expected |
|---|---|
| a cylinder patch with 3, 4, 5, 7, 15 and 30 places evenly spread round its axis | U = 1, 1, 0.5, 0.25, 0.083, 0.037 (to 1e-9) |
| 5 places at 0, 1, 2, 3, 6 steps | n_eff = 4, U = 1 |
| 5 places evenly spread, then one moved toward its neighbour step by step | U rises steadily from 0.5, 1 once within half a step |
| a sphere band 60° round in 6 columns, a strip 60° along the meridians in 6 rows, either turned | 7 places, U = 0.25 |
| a sphere patch of 12 facets, 2 rows by 3 columns | 4 places, U = 1 |
| a strip of facets one wide along a cylinder's axis (one or two places round it) | U = 1 |
| the same places, each with 1 to 6 vertices along the ruling | the same U (merged per place) |
| a full cylinder round its axis on 12 places | no ends: n_eff = 12 |
| a torus patch far round its axis, 4 places across its tube | U from the tube's count |
| a patch moved, turned or scaled | the same U |
| a hypothesis's hold limit, from each of its snapshots to the next | never wider |
| the walk, step 1 (U computed, no user) | no output changed (`ci/equivalence.sh`) |
| the walk, step 3 | the whole-set misreads (`ng.rs`, the ignored tests) counted before and after |

## 9. Plan

1. `Uncertainty` and `uncertainty_of` in `fit_ng.rs`, filled for every fit, with section 8's formula tests. No user
   yet, and no output changed.
2. The trace and the debugger (section 5): U shown on real walks before anything depends on it.
3. The hold limit (4.1) and refit necessity (4.2) in the NG walk, with its whole-set misreads and CPU
   time compared before and after. Any trade-off goes to the user for approval.

## 10. Constants (starting values)

| name | value | unit | what |
|---|---|---|---|
| k | 3 (a circle), 2 (a plane) | places | those that fix the curve whatever it is: from geometry, not tuned |
| `PLACE_SHARE` | 0.5 | of a step | vertices closer along the coordinate than this × the faceting's step are one place |
| `MEASURE_GROWTH` | 1.125 | ratio | a bin grown this many times has its hypothesis's U measured again |
| `END_ROUNDS` | 8 | rounds | the most end-of-walk rounds of refits for bins grown since their last |
| `ARC_FLOORS` | 1° 0.6, 5° 0.4, 10° 0.2 | degrees, U | the least U of points along an open arc shorter than each |
| `LIMIT_DIAG` | 30 | x the diagonal's tolerance (1e-5 x the diagonal) | the most a hold limit may be, and so a fit's deviation |
| `PLANE_RIGHT_U` | 0.5 | U | a plane on one facet with a right-angled corner (else 1); on n facets, over n |
| `RIGHT_COS` | 1e-3 | cosine | a corner is right-angled within it (about 0.06°) |
| `PLANE_OFF_U` | 0.4 | U | a plane with a corner off it past the diagonal's tolerance |
| `HALVING` | 1 | checks | U = min(1, HALVING / (n_eff − k)), 1 for n_eff ≤ k |
| `REFIT_GROWTH` | 2 | — | a hypothesis is fitted again each time its bin has grown this many times |
| `FORK_WIDER` | 2 | — | a fork's hold limit against its finished parent's |
| `ROUND_WIDER` | 10 | — | the widest hold limit in the first round, × the tolerance, and each later round's against the one before (RFC 0001, 4.13) |
