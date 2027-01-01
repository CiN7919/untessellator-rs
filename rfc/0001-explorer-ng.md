# RFC 0001: Explorer NG: several hypotheses in exploring

- Status: draft, second revision after two reviews (2026-12-14); the walk nearest the seed first, likeness its only
  soft barrier (2026-12-15, 4.3; a crease between alike facets not yet stopped at)
- Implementation: started (2026-12-15), not in the painting's flow. `painting::ExplorerNg` in
  `crates/untessellator-core/src/painting/explore_ng.rs`, an `Explorer` no `Exploring` picks yet. Its
  checkpoints record their phases (`Event::Phase`, `EXPLORER_NG_PHASES`) and every hypothesis's changes
  (`Event::ExploreCheckpoint`, `Event::ExploreHypothesis`). Tests: `tests/explore/ng.rs` (what it reads),
  `tests/explore/ng_trace.rs` (the order of operations, from the events; the `steps` feature). A first
  departure from section 4.4: a curved kind not born on an orphan piece alone is tried on the piece and its ring
  (one strip of a curve's faceting is flat, so a piece of orphans alone never shows a curve). Section 4.9's idle end
  counts the facets joined with no bin gaining (`WALK_IDLE` x `CHECK_EVERY`), not checkpoints: on a coarse curve every
  facet or two is a level's end.
- **Superseded in part (2026-12-15) by section 4.13**: each hypothesis grows a region of its own, and scouting another.
  The shared region, its orphans, the members' mask, extension, the slot limit, the idle end and the pieces (home, seed)
  are gone from the code; what follows of them here is the design it came from.
- Further departures (2026-12-15), each found tracing a misread walk; the walk fits with its own copies of the fitter
  and the checks (`fit_ng.rs`, `painting/proof_ng.rs`), so these may be relaxed without touching the classic walk:
  - Section 4.4, extension: before births, a piece of orphans beside an open curved hypothesis's bin is offered to it
    (`Change::Extended`): fitted again on its bin and the piece, it takes the piece where every facet is held by the new
    surface. A curve fitted on one strip of its faceting is any of several (a torus band is a cone's and a sphere's
    too); the strip beside it tells which. A plane is offered none: its facets determine it.
  - Section 4.4, orphans parted: orphans in several pieces (a plane on one strip of a curve parts them) are tried once
    more all together with their ring, for the curved kinds only.
  - Section 4.4, tried: a piece is marked tried whether a birth happened on it or not. A birth the prune ends at once
    otherwise left the piece to be tried again at every checkpoint.
  - Section 4.8, the slot limit: a checkpoint's births may go one past `MAX_HYPS`, the prune then keeping the best. A
    birth the prune is sure to end (the slots full of proven hypotheses, each home piece larger) is not tried.
  - Section 4.4, tried (2): a piece is marked tried only once every kind could be tried on it (with its ring,
    `CURVED_SEED` facets); a smaller one is tried again as it grows.
  - Section 4.9, crossing: only the orphans of pieces births were tried on twice (2 x `SPAWN_MIN` facets) count
    against crossing a soft barrier. A fit on the fewest facets a kind needs is a poor test, so a smaller piece's
    facets are none that nothing holds yet.
  - Holding: the walk's own `lies_along` (`painting/proof_ng.rs`) takes a facet that faces off the surface when its
    centre lies within what its edges allow: a sliver's three corners fix its plane poorly, while a facet across a
    curve (a cap on a rim) lies off it at its centre.
- Scope: exploring (`explore_cloud`) keeps several candidate surfaces at once. Tolerances stay as today: the point
  tolerance (`mesh.exact()`) and the planes' tolerance. Learning a tolerance per kind is
  [RFC 0002](0002-tolerance-per-kind.md), which builds on this one.
- Touches: `crates/untessellator-core/src/painting.rs` (`explore_cloud`, `Grown`, `fit_probed`), `steps.rs` (events),
  `shapes.rs` and the painting tests (the suite), `web/debugger.js` (bins view), `tests/watch.rs`, `tests/memory.rs`

## 1. Motivation

Exploring grows a region from a seed facet. At each checkpoint it fits the kinds in order (plane, cylinder, cone,
sphere, torus) and keeps **one** result: the simplest kind that holds the whole region. Every fit therefore comes
out as one of three things:

- it holds, and becomes the result;
- it is too few to tell, and the walk waits with the last result;
- it is refuted, and the walk falls back to the last result and ends.

So another surface can only *replace* the result, never stand beside it until more facets decide between them.
Whatever happens to hold the region at the moment decides the walk.

Three patterns show the limit. Each has a mesh made by `shapes.rs` as its test (section 8), and a part where it was
found:

| Pattern | What goes wrong now | Found on |
|---|---|---|
| A plane strip running into a fillet | A cylinder through the strip and the fillet's first facets holds, so it displaces the plane. Refuted later, it leaves the walk only the plane's first facets to fall back on. | `testdata/strip-fillet-C` |
| A torus tube whose first ring of facets is an exact cone | The cone holds the ring, and the torus can't grow beside it: the tube is split into a torus and single-ring pieces. | 00000738_003 (private) |
| Two coaxial cones at a crease | The two cones lie exactly on a torus through their three rings. Past the first cone's edge, only the torus holds the region. | 00000861_001 (private) |

The aim is a general way of telling surfaces apart while exploring, not a fix for these three. The rules will change
as it is debugged, so the design rests on a test suite that grows with every fault found.

## 2. Glossary

The words as they are now, with their names in the code: [docs/glossary.md](../docs/glossary.md). Those this RFC began
with:

| Term | Meaning | In the code |
|---|---|---|
| region | every facet the walk has joined, in join order | `Grown::facets` |
| frontier, soft barrier | the walk's perimeter (the region's open neighbours), the nearest the seed first (centre to centre); a facet too unlike the one beside it waits as a soft barrier until the level's end (no step rule, for now) | `explore_cloud`'s `frontier`, `soft` |
| level | the walk up to the point where only soft barriers are left; then the best of them is crossed | `explore_cloud` |
| checkpoint | every `EXPLORE_FIT_EVERY` (12) facets joined, and at each level's end | `next_fit` |
| holds | a surface `s` holds facet `u`: `u`'s corners within `SHORT_REACH` × the kind's tolerance of `s`, and `u` along `s` | `holds`, `corner_dist`, `lies_along` |
| hypothesis | a candidate surface of one kind, with its bin | new |
| bin | the region's facets a hypothesis holds, in join order | new |
| orphan | a region facet no live hypothesis holds | new |
| piece | a connected part of a bin, through the mesh's edges | new |
| home piece | the piece holding the facets a hypothesis was born on | new |
| seed piece | the piece holding the seed facet (none if the bin doesn't hold the seed) | new |
| proven | the hypothesis's shape shows in its facets: its profile circle (`profile_seen`), its largest arc (`arcs_seen`) and an even sag (`sags_even`) | `fit_probed` (working tree) |
| unproven | it holds its facets, but too little of its shape shows to tell it from another surface through the same points | `fit_probed` |
| born, starved, dominated, ended | a hypothesis's states (section 4.2) | new |

## 3. Principle: fit rarely, hold often

| Operation | Cost | When |
|---|---|---|
| `holds(u, s)` | constant per facet: three corner distances, three edge midpoints and the lean | each facet joined, against each live hypothesis; the region again after a refit |
| proof checks | linear in the facets checked (`arcs_seen` sorts them) | at geometric growth of an unproven bin, and after a refit |
| a fit | gathering the points, then an iterative search for the curved kinds (the torus the most) | a birth (on at most `FIT_ON_FACETS` facets), a refit (at a doubling), the winner's last fit |

Fits are bounded by geometric growth, so most facets cost one `holds` per hypothesis and nothing else.

## 4. Design

### 4.1 Data

```text
Hypothesis {
    id: usize,                    // birth order: every tie is broken by it
    kind: Kind,
    surface: Surface,
    proven: bool,
    bin: Vec<usize>,              // facets in join order
    home: usize,                  // a facet of its home piece (the first it was born on)
    fitted_at: usize,             // bin size when last fitted
    checked_at: usize,            // bin size when last proof-checked
    born_with: usize,             // bin size at birth
    followed: usize,                // facets its own following joined, while unproven
    misses: usize,                // facets joined beside its bin that failed it, since it last gained
    state: Live | Starved | Ended(Why),
}

Walk {
    region: Vec<usize>,           // join order; the frontier, inside set and steps as now
    member: Vec<u8>,              // per region facet: a bit per hypothesis slot holding it (MAX_HYPS <= 8)
    orphans: Vec<usize>,
    tried: Vec<(usize, usize, Kind)>,   // failed spawns: the piece's first facet, its size then, the kind
}
```

The `member` mask gives the overlaps between bins in O(1) per facet. It is input-sized, so it is counted in the
ledger.

### 4.2 Life of a hypothesis

```text
          spawn (4.4)
              |
              v
   +------ unproven ------+--- refuted by its refit, or over MAX_HYPS ---> ended
   |          |           |
   |  proof passes (4.5)  +--- dominated (4.8) ---------------------------> ended
   |          v
   |       proven --------+--- dominated (4.8) ---------------------------> ended
   |          |
   |   misses reach STARVE_MISSES with no gain
   |          v
   +----> starved ---- gains a facet from the frontier ----> back to its state before
              |
              +---- at the walk's end, every live or starved hypothesis competes (4.10)
```

### 4.3 The walk

```text
explore(seed):
    region = [seed]; hyps = []; orphans = []
    loop:
        u = the perimeter's facet nearest the seed  # one unlike the facet beside it kept as a soft barrier
        if none:
            if not may_cross(): break               # 4.9
            u = the soft barrier nearest the seed, crossed
        join(u):
            for h in live hyps (id order):
                if holds(u, h): add u to h.bin, set bit, h gains
                elif u is beside h.bin: h.misses += 1
            if no bit set: orphans += u
        if checkpoint:
            for h in hyps (id order):
                prove(h)                            # 4.5
                refit(h)                            # 4.6
            spawn()                                 # 4.4
            starve(); prune()                       # 4.7, 4.8
            following, live hyps in id order    # 4.6
            if idle for WALK_IDLE checkpoints: break  # 4.9
    return winner()                                 # 4.10
```

### 4.4 Births (spawn)

- **When:** an orphan piece reaches `SPAWN_MIN` facets, or no hypothesis is live. The first checkpoint (no
  hypothesis yet) spawns on the region.
- **On what:** the piece's first `FIT_ON_FACETS` facets in join order, the ones nearest its first facet. If they are
  too few to tell for every kind, the ring of bin facets around the piece is added for a second try.
- **Which kinds:** every kind, in KINDS order. Each fit that holds every facet it was fitted on is born, unless it
  duplicates a live hypothesis (same kind, and 90% of its bin shared). The birth holds the piece; it need not hold
  the ring.
  - *Default chosen for now:* every kind, not only the first born. A cone beside a cone must be able to be born even
    where a torus through both holds as well.
- **Its bin:** every region facet it holds (one `holds` each). It is proof-checked at once.
- **A failed spawn** is recorded in `tried` and not retried until its piece has doubled.

### 4.5 Proof

- An unproven hypothesis is proof-checked on its bin when the bin reaches `PROVE_GROWTH` × `checked_at`, when its
  following reaches its cap (4.6), and after every refit that is taken.
- No fit is needed: every facet in the bin holds the surface.
- A proven hypothesis stays proven, except that a refit is taken only if it is still proven (4.6).

### 4.6 Refit and following

- **Refit:** (as implemented, [RFC 0003](0003-fit-uncertainty.md) 4.2, in place of `REFIT_GROWTH`) at once, when a
  facet joins the bin `min(REFIT_SHARE, 1 − U)` × its hold limit or farther off it (at U = 1, every facet), its
  own kind is fitted again: on its facets up to
  `FIT_ON_FACETS`, on a cloud built for the fit past that (4.11). The refit is taken only if every facet of the bin
  holds it, and, for a proven hypothesis, it is still proven. Then:
  - unproven hypotheses are proof-checked (4.5);
  - every region facet outside the bin is tested against the new surface, orphans and other bins' facets alike, so
    the mask and the domination shares stay true.

  A refit that is not taken leaves the hypothesis as it was. An unproven hypothesis whose refit fails to hold its own
  bin ends (refuted).
- **Following:** from each live hypothesis's bin border, in `id` order, the open neighbours its surface holds
  and are no soft barrier (alike the facet beside them) join the region (and the bin of every hypothesis holding them), the one nearest the
  surface first (its farthest corner off it), each joined offering its own neighbours in turn; a refit gathers the
  candidates again round its rebuilt bin. A soft barrier
  waits for the level's end, as the frontier's: a surface holding a neighbour does not carry the walk past a change
  of faceting.
  - An unproven hypothesis's following stops at `UNPROVEN_REACH` × `born_with` facets until it is proven. That
    cap is above two proof checks (`UNPROVEN_REACH` > `PROVE_GROWTH`²), so a hypothesis growing by guidance alone
    still reaches its next check.
  - The cap limits only its own following. Facets the frontier brings still join it.

### 4.7 Starving

- A hypothesis whose `misses` reach `STARVE_MISSES` with no gain is starved: it has reached its border, and it
  stops following.
- It still takes facets the frontier brings. A gain resets `misses` and lifts the starving.
- A starved hypothesis stays in the competition for the winner.

### 4.8 Domination and the slot limit

*(Both gone as implemented: 4.13.)*

- **Dominated:** A is ended when a proven B holds at least `DOMINATED` of A's home piece by area, and B's home piece
  is larger. Kinds don't matter: if B holds A's facets within the tolerance, by the design rule B is that face too.
  This is where a more complex kind takes a simpler one's facets.
  - *Which tolerance B must hold A's facets at* is open question 3. Until it is decided, step 5 implements both (B's
    tolerance, or A's when it is tighter) behind a constant, and reports both.
- **Over `MAX_HYPS`:** unproven ones end first, the smallest home piece first, ties by `id`; then proven ones the
  same way.

### 4.9 The walk's end

The walk ends when any of these holds:

- the frontier and the soft barriers are exhausted (as now);
- `WALK_IDLE` checkpoints pass with no bin gaining (orphans alone don't keep a walk alive);
- `may_cross()` is false: no soft barrier is crossed while the orphans outside every live bin's ring exceed
  `ORPHAN_SHARE` of the region. This is today's "back to the last result": when nothing holds what the walk keeps
  reaching, it stops reaching further.

Every facet joined, and every fit, counts toward the painting's work (`WORK_PER_FACET`), not only the result's
facets.

### 4.10 The winner

*(Step 3 as implemented: the least off per facet, 4.13.)*

1. Only a hypothesis whose bin holds the seed can win. It is judged on its seed piece. Others still dominate and are
   pruned by their home piece.
2. An unproven candidate is proof-checked on its seed piece; proven there, it competes.
3. Among the proven, not dominated: the simplest kind (KINDS order), then the largest seed piece by area, then `id`.
   Domination (4.8) has already settled where a more complex kind covers a simpler one, so this is today's rule ("the
   simplest holding wins") among surfaces that hold different facets.
4. **The last fit:** the winner is fitted once more on its seed piece (on a cloud if large). The new surface is kept
   if every facet of the piece holds it, and the old one otherwise. The region's starting tolerance in `Game::seed`
   comes from this surface's farthest corner, so it must not be an extrapolated birth fit.
5. **The result** is the seed piece. Every other facet joined goes back to the free pool. With no proven candidate, a
   plane on fewer facets, as now.

### 4.11 Clouds

- A hypothesis keeps no cloud.
- A fit on more than `FIT_ON_FACETS` facets builds one (`Cloud::build`: 32 points, or 64 past 512 facets) and drops
  it afterwards.
- Refits happen at doublings, so the builds total a small multiple of the bin.
- A cloud built fresh spreads over its whole bin. A cloud grown a facet at a time lags the region it samples.
- If the sets show refits building too often, a cloud is cached per hypothesis, as an optimisation.

### 4.12 What the rules decide, and what they don't

- **Holding decides membership.** A surface that holds facets within the tolerance takes them, by the design rule
  (outline over sub-micrometre deviation). A tangent cone ring a torus holds becomes part of the torus. When that is
  wrong, the tolerance is wrong, not this rule.
- **Proof decides who may win.** Two coaxial cones lie exactly on a torus through their three rings, and only the
  proof rules (`profile_seen`, and the 3-point fillet rule in `tube_even`) keep that torus from winning. These rules
  will change during debugging, each change driven by a test.

### 4.13 Regions apart (as implemented, 2026-12-15)

In the shared region a kind had to be born on whatever the walk had reached when its first hypotheses took over, and the
walk ended once no bin gained: some kinds never had facets enough to be told. So:

```text
explore(seed):
    scout up to 96 facets from the seed; hyps = []                         # first, before any surface is tried
    for cap in 10, 100, ... x the tolerance, up to LIMIT_DIAG:              # the rounds
        for kind in plane, sphere, cylinder, cone, torus:                   # the cheapest to fit first
            settle kind: births on the first 12, 24, 48, 96 (PASSES) of the facets scouted
        for kind in the same order:
            follow its hypothesis, and fork it with a wider limit, up to cap
        if there is a clear winner against surfaces farther off than cap: break
    return winner()
```

- **Scouting** takes the open neighbour nearest the seed; one unlike the facet beside it (`ALIKE`) is a soft barrier,
  crossed when nothing else is left. No surface has a say in it.
- **A kind is settled** when one of it is likely (RFC 0003, 3.5), or when it was a misfit `BIRTH_TRIES` times, once each pass. On
  too few facets to tell it only waits. One open but unsure settles nothing: born on too few facets, it gives its
  place to a surer birth on more.
- **A birth is fitted on every facet scouted it is tried on** (`FIT_ON_FACETS` is the last pass's size), not on a cloud of
  32 of them: the last pass would show the fitter fewer facets than the one before.
- **Every kind settles before any grows.** Growing at each pass of scouting left a kind born
  on too few facets, or ruled out on them.
- **Births**: a kind is tried on all the facets scouted, then on fewer from the seed on (`BIRTH_SHRINK`), since those past
  an edge let no surface hold them all. At least `CURVED_SEED` facets, for a plane too: every two facets of a curve's
  faceting are flat.
- **Following** is a hypothesis's only growth. Its bin is its region: one piece, the seed in it; bins may share facets,
  and none sees another's. Of the open neighbours its surface holds, the one costing least joins first:

  ```text
  cost = corner off / hold limit + weight × (1 − likeness to the bin's facet beside it)
  ```

  The weight goes by the hypothesis's level (RFC 0003, 3.6; before, it was U). While the surface is uncertain, a facet unlike its neighbour comes late; once it is certain, the surface alone
  decides. The cost orders only: whether a facet joins is its hold test's to say. Before, a gate (likeness until U fell
  under 0.1) held unlike facets back, and with only shut gates left the one nearest the surface was crossed to, however
  unlike: a sliver a little nearer before a facet well shaped. Refusing a facet costing over 1 as well was measured: it
  turned away true ones of irregular facetings (71 misread against 69).
- **Scouting's order** (2026-12-16) is one cost, with no soft barrier: the distance from the seed × `UNLIKE_FARTHER` (100) to
  the power 1 − likeness. Where this text speaks of soft barriers (4.3 on) it tells the rule before. Measured, the
  misreads on the whole ng set and the tori won on 1152 generated fillets:

  | scouting's order | misreads | tori |
  |---|---|---|
  | likeness under 0.7 a soft barrier | 25 | 667 |
  | distance × (1 + k (1 − likeness)), k = 1, 4, 10, 50, 200 | 120, 30, 14, 12, 12 | 253, 607, 638, 629, 608 |
  | distance × k^(1 − likeness), k = 20, 100, 1000 | 8, 8, 8 | 667, 666, 667 |

- **The bend across an edge** (2026-12-17, `bend_ng`). A facet small against the hold limit lies within it however it is
  turned, so a facet joins across an edge only where the two bend there as the surface does: each one's lean (its normal less
  the nearest the surface has between its corners) may differ by at most `NOISE_TIMES` (4) × the hypothesis's noise, at least
  `LEAST_BEND` (4°), and what the mesh's rounding may turn the two. The noise is the mean of that difference over the edges it
  took, begun at 5° as if one edge had shown it. A facet standing up on the surface (its corners along an arc) is excused only
  where they lie on it to the mesh's rounding: its own sliver; within the tolerance alone it is another face's. A birth keeps
  the facets its seed reaches so, and is none where that is less than half. `BEND_MAX` (30°) stays the hard stop before it.
  On 324 parts, against none:

  | the least | on the surface | turns | perimeter ÷ diagonal | RMS, summed | misplaced |
  |---|---|---|---|---|---|
  | no rule | 99.762% | 5287 | 4578.4 | 9.58e-4 | 4177 |
  | 1° | 99.850% | 5506 | 4603.4 | 8.46e-4 | 3647 |
  | 2° | 99.845% | 5443 | 4598.4 | 8.70e-4 | 3822 |
  | 4° | 99.786% | 5310 | 4589.8 | 7.80e-4 | 3762 |
- **Refits.** One followed is fitted again in place each time its bin
  doubles (`REFIT_GROWTH`). Before, a facet past a share of the limit asked for a fit at once: every one at U = 1, and
  at a low U any no better than the fit's own worst, so a rough face was fitted again at almost every facet.
- **Forks.** With nothing left within its hold limit a hypothesis is finished, and a fork goes on from it: the same bin, a
  surface fitted on all of it, the limit twice as wide (`FORK_WIDER`), never past the round's. All stay open for the winner's
  comparison, but for a fork that was not worth its wider limit (2026-12-17, `outweighed`): finished, its area grown by a
  smaller factor than how far its farthest corner lies off it (at least the tolerance), against the one it was forked from. It
  is rejected, and that one is forked no more, in later rounds either. One that gained nothing is no worse, and stays.
  Measured on two profiles with every corner moved, 108 walks, the share of the face held and (leaked):

  | corners moved by (× tolerance) | no forks | the largest stands | within 2 × | within 4 × |
  |---|---|---|---|---|
  | 1 | 99% (0) | 100% (0) | 100% (0) | 100% (0) |
  | 2 | 81% (0) | 90% (2.3%) | 87% (0) | 88% (0.5%) |
  | 4 | 42% (0) | 52% (4.2%) | 51% (0.5%) | 52% (0.5%) |
  | 8 | 10% (0) | 16% (1.3%) | 16% (0) | 16% (0.5%) |

- **Rounds** (2026-12-16). Fitting was 93% of the NG pipeline's CPU, a torus or a cone four fifths of that, and two thirds
  of it on fits refused. So the kinds have their turns the cheapest first (a fit took 0.13 ms for a plane or a sphere,
  0.9 a cylinder, 3.4 a cone, 4.8 a torus), with no hold limit past the round's, and the walk ends at the first round with a clear winner. The next round widens the cap (`ROUND_WIDER`, 10):
  the hypotheses go on from their bins, and the kinds with none are tried again, their births held to their fits' own
  hold limits. Before, a birth was held to 2.5 x the tolerance whatever came after, so a rough face had none.
- **A clear winner** is proven and likely, holds each of the first `CLEAR_FACETS` (48) facets scouted, and by *off per
  facet* a rival as near as any still to come may lie would have to hold more than as many. Holding fewer facets says little:
  a cylinder holds a patch of a torus. Measured with the NG pipeline on 39 parts and the generated shapes:

  | | CPU | parts ≥ 99.5% on their surface | turns | fillets read as tori | rough faces' kind right, corners moved by 4, 8 × tolerance |
  |---|---|---|---|---|---|
  | every kind, by turns | 91 s | 29 | 1156 | 665 | 57, 23 of 108 |
  | rounds, clear at 12 facets | 63 s | 29 | 1360 | | |
  | rounds, clear at 24 | 66 s | 29 | 1205 | 665 | |
  | rounds, clear at 48 | 67 s | 29 | 1200 | 665 | 56, 24 |
  | and births in the wider rounds (as it is) | 75 s | 28 | 1192 | 734 | 101, 96 |

  (All with the solver stopping at a gain under 1e-4 of its cost, `LEAST_GAIN`; at 1e-14, as before, the first takes
  179 s, with 30 parts.)
- **Every kind has its turn before one is clear** (2026-12-16). The table above is of a walk that ended at a clear winner
  after any kind's turn, on a guess of what the kinds not tried might hold. The guess was wrong in both ways: a sphere
  tried before the cylinder took patches a cylinder held as near (8 of 12 such ends), and a cylinder, on a wide limit,
  facets a torus or a cone held nearer (21). Measured, with the levels of RFC 0003, 3.5:

  | a clear winner may end the walk | CPU | parts ≥ 99.5% | mean | turns | groups | misreads | tori |
  |---|---|---|---|---|---|---|---|
  | after any kind's turn, the others not tried | 66 s | 32 | 99.0% | 1211 | 6512 | 8 | 737 |
  | every kind tried, after any is grown | 79 s | 31 | 99.0% | 1450 | 6807 | 142 | 746 |
  | every kind tried and grown (as it is) | 89 s | 32 | 99.4% | 1175 | 6505 | 8 | 737 |

  Trying alone is worse than neither: one just born, not grown, was the clear winner and kept the few facets it had.
- **The winner** (2026-12-16; since 2026-12-17 of all the open ones, however likely): of the likely ones, or with none of those possible (a level by each kind's own rule: RFC 0003, 3.5), the least *off per facet*: the farthest corner of the bin off the
  surface, at least the kind's tolerance, ÷ the facets in the bin. So of two, one `k` times farther off wins only with more
  than `k` times the facets. It replaces "the simplest kind, then the largest", domination (4.8) and the choice in a line
  of forks, all of which dropped a nearer surface before it was compared. Measured by the NG pipeline on 39 parts:

  | off per facet decides | parts ≥ 99.5% on their surface | mean |
  |---|---|---|
  | nothing (the rules before) | 23 | 96.3% |
  | the winner alone | 23 | 96.2% |
  | the winner and domination | 26 | 96.3% |
  | and the choice in a line | 30 | 98.8% |
  | among every generation, no domination | 30 | 98.6% |

- **No slot limit**: at most one open hypothesis of each kind, and its forks.

- **Overlap** (2026-12-17, `ExplorerNg::overlap`, off by default; `--overlap`). On, a walk takes the facets other regions
  hold as well; seeds are still taken only where nothing is painted. Who is painted a shared facet is open: the largest
  region, for now. Measured on 324 parts with it on: turns 5310 to 5072, perimeter ÷ diagonal 4589.8 to 4555.6, area on its
  surface 99.786% to 99.606%, misplaced 3762 to 5067, CPU +40%; painted by the first region to take it: turns 5802, perimeter
  4665.9, 99.701%, misplaced 5865.
- **Claims** (2026-12-26, `painting/claim_ng.rs`, always on but with overlap). Whichever walk comes first takes what lies
  within the tolerance: a plane the first strips of the round it runs into. So as each region is added, facets on its border
  go from the region that curves less to the one beside it that curves more (a plane; a cylinder or a cone; a sphere or a
  torus), whichever of the two is the new one, before the next walk. The facets from the border on that lie nearer the
  claimer are taken together, then all it may hold: single ones standing out dropped, holes filled, then in connected
  parts, each only where the two outlines are together no rougher and the region left stays in as many pieces. Where the
  outlines are as rough, the part must lie on average at least twice as near the claimer and face as it does better; where
  they are smoother for it, it need only lie no farther by more than a quarter of the tolerance and face no worse than the
  rounding tells. A region of
  too few facets to tell its surface (no more than the numbers that fix one of its kind: a facet alone, a plane) fits them
  perfectly whatever they are of, so its fit counts for nothing: any region that tells its own, a plane too, may claim them,
  each within the mesh's tolerance and bent from it as its surface is, or, two of its sides on the claimer, bent smoothly; a
  needle no higher than the tolerance however it stands; and one leads on to the next. Measured on 324 parts: 83 changed;
  regions 19958 to 19454, turns 5657 to 5433 (71
  parts better, 12 worse, by 3 at most: where a small region goes, corners of three regions, which count no turn, become
  corners of two), perimeter ÷ diagonal 4542.0 to 4526.4 (no part worse), misplaced 1617 to 1477 (34 better, 3 worse by
  one), RMS, summed, 4.55e-4 to 4.40e-4, on its surface the same, instructions +0.44%. Tried: each facet judged alone (a noisy mesh's sphere and the
  cylinder it ends lie so close that every other facet failed, and the single ones left were too rough to go: turns 5539,
  misplaced 1508); twice as near asked for always (5512, 1484), or nearer where smoother (5498, 1470: patches stayed for
  differences far under the noise); a tenth of the tolerance (5491, 1467, a noisy part's spheres not whole); a facet only a
  little nearer (it moved where neither surface suited it); the border's length in place of its roughness (half strips
  went, their diagonal as long as their side: 63 turns to 92 on a gear). Manual painting on the page claims alike, by the
  same function, and tries the facets beside its region that nobody has clicked, which the flow comes to walk from.
- **Retaking** (2026-12-29, `painting/retake_ng.rs`, always on but with overlap). The seeds are the most curved facets
  first, and some lie where a round meets its neighbour: such a walk may win a loose surface across both, and the walk that
  finds the true one later stops at it. So as each region is added, one whose farthest corner lies ten times nearer its
  surface than another's does takes back from that one the facets it reaches smoothly that lie on its own as closely,
  whichever of the two came last; a region that lost half its facets or more is opened again and walked anew, a facet
  once at most. Measured on the gallery: whole 11071 to 11150 (no part fewer), turns 3939.5 to 3710.8, border vertices off
  554 to 251, instructions +0.5%. Tried: overlap in its place (more faces whole, but many parts lose some); what is left never opened
  (small faces lost with it); opened for a tenth lost (two more faces whole, instructions past +2% on some sets); a plane
  taking from a plane too (a nearly flat face fell into its steps, all lower than the tolerance).
- **Tori with a point** (2027-01-01, `painting/pointed_ng.rs`, always on but with overlap). A torus whose tube is wider than
  the circle it is carried round comes to a point on its axis. A round wall that runs on into a flat one may lie on such a
  torus with every corner, the axis right through the flat wall's facets, and no face is smooth there. Once every facet has
  a region, one that still holds facets round its point is read as the cylinder or the sphere that holds all of them, where
  one does; else they are opened, and walked again with no such torus competing, nor winning by its last fit, whose starts
  are searched for anew. The retaking and the claims give no torus a facet it comes to a point on, whenever they run. A
  face that does come to a point (a nose turned from an arc, a dimple) keeps its torus: its facets have a corner at the point
  and run out from it about as steeply as the torus does, while the flat end or the sphere's pole a torus lies near is all
  but level there. Tried: refused in every walk from the
  start (it often holds a round face's facets for another region to take later: two parts worse); always walked again (the
  new walks took facets of the right regions beside: three faces fewer whole on two parts).
- **The flow** (2026-12-16): `painting::surfaces_ng`, the NG pipeline's loop, walks from each facet no region has, the most
  curved first; what wins is a region as it stands. A region's tolerance is capped at `SHORT_REACH` × the mesh's, as the
  classic flow's, so facets a walk held by a wider limit count as off their surface.

Known limit: from a seed beside a tangent edge, the facets nearest the seed lie on both faces, and fewer of them show too
little of either. Trying births on one side of each edge by the seed was measured and dropped: more walks misread (90
against 70), at two thirds more CPU time.

## 5. Worked example: a plane strip into a fillet

The `strip-fillet-C` pattern: a plane strip of 20 facets, tangent to a quarter-cylinder fillet. Facet counts are
approximate; the test pins them.

| Checkpoint | Region | Hypotheses (bin) | Orphans | What happens |
|---|---|---|---|---|
| 12 | 12 | — | 12 | spawn on the region: P (plane, proven) is born, holding 12 |
| 24 | 24 | P (20) | 4 fillet facets | under `SPAWN_MIN` (6): no spawn; P starts missing at the strip's edge |
| 36 | 36 | P (20), starved | 16 | spawn on the orphan piece: C1 (cylinder, unproven, through the strip's edge and the first fillet facets) and C2 (the fillet's cylinder, proven once its arc shows) |
| 48–680 | grows | P (20), C1 (capped, misses), C2 (grows by guidance) | few | C2 takes the fillet; its bin also holds the strip if the strip lies within the tolerance of C2 |
| end | 680 | C2 dominates C1; and P if it holds the strip | — | the winner is C2 if it holds the seed, else P on its 20 facets with C2's facets back to the pool |

Today's walk ends as C2 on 680 facets, through waiting. Here it gets there without waiting, and without a wrong
cylinder taking the plane's facets.

## 6. Contract for implementers

```rust
fn explore_cloud(t: usize, mesh: &Mesh, owner: &[usize], face_tol: FaceTol, plane_tol: f64, watch: &Watch)
    -> (Surface, Vec<usize>)          // the winner's surface and seed piece; today also a Cloud
```

- `Game::seed` builds the region's cloud itself (`Fill::add_still` already does when given none).
- Tolerances are unchanged: a plane is held at `plane_tol`, every other kind at `mesh.exact()`, as in the working
  tree. No caller of `mesh.exact()` changes meaning here; RFC 0002 lists those that would.
- New private types: `Hypothesis`, `Walk`. Nothing is exported.

## 7. Constraints (AGENTS.md)

- **No panics, always stoppable.**
  - Loops over bins, the mask and the region ask the watch.
  - `MAX_HYPS` bounds the inner loops.
  - The watch is asked before any bin is picked in spawn, prune or the winner, and a stopped walk returns nothing.
  - The bins, `member`, `orphans`, `tried` and fit clouds are counted in the ledger, and added to `tests/watch.rs`
    and `tests/memory.rs`.
- **Cost:** CPU time is measured at every step (CPU, not wall time, on parts fully on their surfaces). A significantly
  slower step needs another solution, not re-recorded times.
- **Core:** math only, `super::` paths, builds for WebAssembly, deterministic (ties by `id`, growth in `id` order).
- **Generic:** constants are geometric; core comments describe the geometry and never name parts.
- **Approvals:** any step that lengthens outlines or adds turns, or trades parts against each other, needs the user's
  approval before its baselines are regenerated.

## 8. Testing

The suite is written first and kept growing. Its meshes are made with `shapes.rs`; none are stored. Each test is
marked with the plan step it gates (section 10). Until that step lands, it is ignored with its known fault named.

| Test | Gates step |
|---|---|
| each primitive read as itself, as made, turned, moved and scaled 0.001 (exists) | 1 (passes now) |
| two planes at a crease stay two | 1 |
| a plane beside a large-radius cylinder stays apart | 5c |
| a cylinder beside a cone of a close angle stays apart | 5c |
| a plane strip into a fillet: the walk ends as in section 5 | 5a |
| a torus tube whose end ring is an exact cone is one torus | 5b |
| two coaxial cones at a crease stay two cones (the torus through their rings never wins) | 5b |
| a fillet tangent to a plane and a cylinder is one torus or cylinder, as made | 5c |
| the same mesh seeded in each face returns that face | 5d |
| coarse faceting of each case above; the rim-to-rim wall (ignored now) | 5d |
| a run twice gives the same result | 3 |
| the surface holds every bin facet after every refit (a check in tests only) | 4 |
| a stopped watch returns nothing that is indexed | 3 |
| a walk on a freeform patch no kind fits ends within a bounded number of fits | 4 |

Each fault found while debugging becomes a test, ignored with the fault named until it passes. The gallery sets show
what breaks; the suite shows why.

## 9. Observability

- Events (recorded with the steps feature only):
  - `ExploreHypothesis { id, kind, home, proven, bin_len }`;
  - `ExploreHypothesisEnded { id, why }`;
  - `ExploreFit` gains the hypothesis id;
  - `ExploreVerdict` lists the live ids.
  - Bins are given as lengths; their facets follow from the joins and the ids.
  - As implemented, in a full recording only: `ExploreBin` (each hypothesis's snapshot) and
    `ExploreMissed { facet, id, why }`, a facet tested against a hypothesis (as it joins, or as a refit drops it from
    the bin) and left out, with why and how far: a corner off (in the kind's tolerances, a bin holds up to
    `SHORT_REACH`), an edge's midpoint off (in what the edge allows, up to 1), or its facing (degrees past what its
    edges allow). `ExploreTally { id, facet, joined, fresh, misses, followed, due }` carries a hypothesis's counters
    between its snapshots as each facet changes them (into its bin, a miss beside it, its following), so the
    debugger shows the walk's own state at every decision, not the last snapshot's. `ExploreAdmitted { id, facet, from, weight,
    alike, cost, held }` says why a facet joins a bin: its cost and what it is made of (4.13), and its test's
    measures against their limits (corner, edges, facing, the refit threshold).
  - `ExploreScouted`, in a full recording only: the scouting after each facet it takes, each change of a hypothesis
    and each kind's births: the neighbours waiting, the soft barriers and those crossed, how far it reached, and each
    kind as it knows it (last tried at, misfits, decided by which hypothesis). The NG window shows it.
- `ci/equivalence.sh` compares the output files, not the events.
- `web/debugger.js`: the bins in one colour each, shared facets hatched; the winner and why.

## 10. Plan

Each step is measured on its own (the suite, the small and medium sets, CPU time) and reported against the
baselines before the next one starts.

1. **The suite**, on today's walk: what passes, and what fails as known faults.
2. **The reference commit.**
   - The 100-diagonal plausibility limit on its own commit (a trade-off needing approval).
   - `fit_probed`, the sag check and the 3-point fillet rule, behind constants, at their current behaviour.
   - The resulting commit is the **reference**.
3. **Restructure, no change in output** (`ci/equivalence.sh <reference>`). One hypothesis, the reference's
   semantics exactly:
   - a miss fits the region again;
   - "held, not proven" is taken for now;
   - no kind holding means going back to the last proven result;
   - the end-of-walk refit of every kind stays;
   - the result is the region's first n facets;
   - the plane on fewer facets stays.
4. **Bins and `holds` per facet**, one hypothesis: off facets become orphans rather than refuting it, and the end
   follows 4.9. An output change, measured.
5. The NG walk, one mechanism at a time:
   - **5a.** Two slots (`MAX_HYPS` = 2): the last proven result and one challenger, no births from orphans.
   - **5b.** Births from orphans (4.4), `MAX_HYPS` = 4.
   - **5c.** Starving and domination (4.7, 4.8).
   - **5d.** The winner rule and the last fit (4.10).
6. **Clouds removed** (4.11): fits up to `FIT_ON_FACETS` on facets, a cloud built for larger ones. This also changes
   the fill, since `add_still` then builds each region's cloud afresh.
7. **Tune the constants** against the suite and the sets. Every rule change comes with a test.

Open questions blocking steps: 1 (no acceptance criterion for step 5's CPU time), 3 (step 5c, run both ways until
decided).

## 11. Constants

Existing ones keep their values. New ones are starting values, all to be measured.

| Name | Exists | Start | Unit | Meaning | Section |
|---|---|---|---|---|---|
| `EXPLORE_FIT_EVERY` | yes | 12 | facets | facets joined between checkpoints | 4.3 |
| `SHORT_REACH` | yes | 2.5 | × tolerance | how far a facet's corners may lie off a surface that holds it | 2 |
| `CURVED_SEED` | yes | 6 | facets | the least region a curved kind is fitted on | 4.4 |
| `MAX_HYPS` | new | 4 | hypotheses | live at once (at most 8: the mask) | 4.8 |
| `SPAWN_MIN` | new | `CURVED_SEED` | facets | an orphan piece that starts a spawn | 4.4 |
| `FIT_ON_FACETS` | new | 64 | facets | the most facets fitted directly; more, on a cloud | 4.4, 4.6, 4.11 |
| `PROVE_GROWTH` | new | 1.5 | ratio | bin growth that asks another proof check | 4.5 |
| `REFIT_GROWTH` | replaced | — | — | by RFC 0003's refit as a facet asks (`REFIT_SHARE`) | 4.6 |
| `UNPROVEN_REACH` | new | 3 | ratio | an unproven hypothesis's following, × `born_with` (above `PROVE_GROWTH`²) | 4.6 |
| `STARVE_MISSES` | new | `EXPLORE_FIT_EVERY` | facets | misses with no gain that starve a hypothesis | 4.7 |
| `DOMINATED` | new | 0.9 | share of area | of a home piece held by a larger proven one | 4.8 |
| `WALK_IDLE` | new | 2 | checkpoints | with no bin gaining, that end the walk | 4.9 |
| `ORPHAN_SHARE` | new | 0.5 | share of facets | orphans outside every bin's ring past which no soft barrier is crossed | 4.9 |

## 12. Alternatives considered

- **"Held, not proven" as the single result** (in the working tree). It fails the plane strip into a fillet: the
  wrong fit displaces the proven plane and leaves nothing to fall back on.
- **Two slots: the last proven result plus one challenger.** It covers the strip and the torus ring at about twice
  today's fit cost. But a third surface has to wait, and which challenger is kept decides the result. It is step 5a.
- **A fresh cloud for small regions only.** Cheap, and it may let the torus ring show, but it doesn't touch the
  single-candidate problem. It is part of step 6.
- **Fix the merge afterwards** (`merge_neighbours`, `merged_fit`). Local, but it repairs one pattern after the fact,
  and the walk's wrong choice still shapes everything claimed after it.

## 13. Open questions

1. **CPU target** for step 5: what slowdown of exploring, on which set, is acceptable?
2. **Runners-up:** should proven losers seed later walks? Cheaper, but it changes which walks run.
3. **Domination across tolerances:** must B hold A's facets at A's tolerance when it is tighter? (A plane is held at
   the planes' tolerance, a curved kind at the point tolerance.)
