# Panics, the watch and the tolerance in detail

Read before changing `crates/`. The rules that always apply are in `AGENTS.md`.

## No panics in the core

`untessellator-core` is a library other programs embed, so it must not bring them down:
- no `unwrap`, `expect`, `panic!`, `assert!` (`_eq`, `_ne`, `debug_`), `unreachable!`, `todo!` or
  `unimplemented!` outside `#[cfg(test)]`;
- every way to fail returns its error to the caller (`Result`, or `Option` where "no answer" is normal), up to a
  public function: `Mesh::new` (coordinates that are not whole facets), `Mesh::set_tolerance`, `brep::build`. Input
  is not trusted: an empty, degenerate, non-finite or malformed mesh gets an error or an empty answer, not a panic;
- a facet number a caller gives may be one the mesh has none of, and a painting, regions or events may be of
  another mesh: a public function reads them through `Mesh::corner` (no point: NaN), `Mesh::edges` (no neighbours)
  or `.get`, never `mesh.adjacency[t]` or `mesh.areas[t]`, and gives an empty answer (a fit of such a region is
  none, `measure` leaves the facet out, `validate` reports it). A tolerance comes from the mesh's own public
  fields, so bounds made of it are held with `geom::clamped`, not `f64::clamp` (which panics when they are no
  range), and a loop that widens by it ends when it is no length;
- a facet given twice (the same corners in the same turn) is left out before the mesh is built (`mesh::once`, in
  `Mesh::new`), told as a note and counted in `Mesh::repeated`; one that two bodies own, each needing it to be closed,
  stays. A mesh's facet numbers are therefore its own:
  `Mesh::given` is the number the caller gave, and what a caller gets back by its own numbers
  (`Reconstruction::triangles`) goes through it;
- where the code holds by construction (a list it just filled is not empty), say so with `let ... else` that skips
  the case, `unwrap_or` or `filter_map`, not an `unwrap`;
- floats are compared with `geom::cmp_f64` or `total_cmp`, never `partial_cmp(..).unwrap()`; a poisoned lock is
  recovered (`unwrap_or_else(PoisonError::into_inner)`).

The lints in `crates/untessellator-core/src/lib.rs` deny these, and `ci/check.sh` enforces them (its "no panics"
step: clippy, and an `assert` scan). Don't allow them away. Indexing out of range is not linted: keep indices
within what was checked. The other crates and the tests may `unwrap` where a failure is a bug in them.

## Every loop can be stopped, every large array is counted

A caller must be able to stop the core at any moment (`watch::Watch`: `cancelled`, or the memory quota), and get
`Error::Cancelled` or `Error::OverQuota` back within milliseconds. So in `untessellator-core`:
- **No loop or recursion runs more than 1000 iterations (`watch::ASK_EVERY`) without asking the watch.** Any loop
  whose length grows with the input (facets, vertices, edges, groups, regions, points, residuals, recursion depth or
  calls) goes through it: `watch.spans(n)` (spans of at most 1000, each a plain inner loop: the fast form for hot
  loops), `watch.watched(iter)` / `watch.indices(n)`, `watch.map` / `watch.map_indices` for a collect, or
  `watch.ticks(k)` before `k` more iterations (a `while`, a recursion, a `retain`). Nested loops share one count per
  thread, so an inner loop of a constant length needs nothing. A loop bounded by a constant under 1000 (a facet's
  corners, a surface's parameters, the kinds) is exempt.
- **Every array or map that grows with the input is counted** in the ledger as it fills: a structure kept across
  stages with `watch.hold(Holder, bytes)`, an array a stage fills with `watch.charge(what)` set at its spans
  (`Charge::at`, `vec_bytes`, `map_bytes`). Counted from lengths, the numbers are the same on every machine.
- **Once stopped, a result is discarded.** A loop that stops leaves its arrays short: check `watch.stopped()` before
  indexing them or using what was computed, and return (an empty answer, `None`, or the stage's `watch.check()?`).
  Never index an array a watched loop filled by a length computed before it.
- The cost is held to 1-2% CPU: in a hot loop, prefer `spans` with a plain loop inside to a per-item adapter, and
  check with `ci/equivalence.sh` (outputs the same, CPU within 2%).
- `tests/watch.rs` stops a run at every ask in turn and requires it to return, without panicking, within 250 ms;
  `tests/memory.rs` checks the ledger against an allocator's count. Add a stage's arrays to both when adding one.

## The tolerance: each region's own

A mesh may be a few micrometres less precise than the default tolerance (1e-5 x the diagonal, or `--tol`) assumes:
its mesher leaves slivers along seams, a little off the faces they belong to. Each region has a tolerance of its own,
set when it is taken: a little past the farthest corner of the facets it was read on, up to 2.5 times the mesh's
(`painting.rs`, `WIDEN_MARGIN`, `SHORT_REACH`), and its group is judged against that
(`Group::tol`). Every baseline has a `tol_rel` column, the tolerance (x the diagonal) a part was painted at: the
default, or its `tol=` hint.

Deal with tolerance generically: improve the regions' own tolerances rather than giving a part a `tol=` hint.
