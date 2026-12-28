# The web page: working on it

Read before changing `web/`. The rules that always apply are in `AGENTS.md`. What the page does and the module's calls
are in `web/README.md`: long, so search it for the part concerned and read that, not the whole.

## Where things are

| To change | Files | In `web/README.md`, search for |
|---|---|---|
| The module's calls, their buffers and info | `web/wasm/src/lib.rs`, `patches.rs`, `gap.rs`, `meet.rs` | the call's name, as `faults()` |
| The bar, the views, the side panel | `app.js`, `index.html`, `style.css` | `**Colour by**`, `**Navigation**`, `**Bodies**` |
| Pan, orbit, zoom | `app.js` (its navigation part), `pan.js`, `navcube.js` | `**Navigation**` |
| The workflow's bar: what each step says, which is next | `steps.js`; `stepsShow` in `app.js` | `**Steps**` |
| The B-rep state (Check on the page) | `brep.js` | `**B-rep**` |
| The Edit state, patches and extrusions by hand | `edit.js`, `lines.js`; `web/wasm/src/edit.rs`, `edit/` | `**Edit**`, `**Edit extrusion**` |
| Border lines, seams, curves through vertices | `barriers.js`, `lines.js`, `seam.js`, `curve.js` | `**Barriers**` |
| The models kept, `.untess` files | `store.js`; `web/wasm/src/edit/save.rs` | `**Across versions**` |
| The experimental views | `app.js`; `web/wasm/src/manual.rs` for Manual | `Experimental features` |
| Generate: the dialog; the shapes | `shapes.js`; `crates/untessellator-shapes/src/catalogue.rs` | `**Generate**` |
| The debugger | `debugger.js`; `web/wasm/src/debug.rs` (feature `steps`) | `**Debug mode**` |
| Building, the one-file page, the releases' site | `build.sh`, `bundle.py`, `site.sh`, `versions/` | `## GitHub Pages` |

## Trying a change

```sh
web/dev.sh                                                      # serves the page, rebuilds and reloads on a change
node --test web/*.test.mjs                                      # the scripts' tests
cargo test --manifest-path web/wasm/Cargo.toml --features steps # the crate's tests
```

The page needs HTTP: it does not work opened from disk, but for the one-file page. The root's `cargo test` and
`cargo clippy` do not reach `web/wasm`, a workspace of its own; `ci/check.sh` checks it.

## What is easy to miss

- **A new script** is imported by `app.js`, added to `sources` in `bundle.py` (else the one-file page breaks, and the
  gate does not see it) and to the list of scripts parsed in `ci/check.sh`; its tests, if any, get a line there too.
- **`seam.js`, `lines.js`, `curve.js`, `store.js`, `steps.js` and `pan.js`** use no page and import no three.js, so that Node can test them:
  keep them so.
- **A new button** needs its hint in `HINTS` (`hints.js`), or `hints.test.mjs` fails.
- **A saved format that was released never changes.** A new one takes the next number, keeps the old readers, and gets a
  file in `web/wasm/testdata/` and a test that opens it (the rules: the heads of `store.js` and `edit/save.rs`).
- **No request to another site**: the Content-Security-Policy in `index.html` forbids it, and `bundle.py` gives the
  one-file page a stricter one. Never loosen either to make something load. `worker.js` starts from a Blob and asks the
  page for its modules.
- **A buffer's layout** is written in Rust and read in the page's scripts: change both, and its record in
  `web/README.md`, together.
- **Tests that make the page's own calls** share the module's state: each takes `alone()` first.
