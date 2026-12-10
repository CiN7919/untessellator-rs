# Untessellator in the browser

A page of its own that paints a mesh with the core crate built for WebAssembly: open an STL (or OpenCTM) file, see it,
set the tolerances (or leave them empty: read from the mesh, as the command line does), paint, and look at the result
by group, type, fit verdict, deviation and face distance, as the command line's report viewer shows them.

    web/build.sh                          # builds web/wasm into web/pkg/untessellator_web.wasm
    python3 -m http.server -d web 8080    # then open http://localhost:8080

It must be served over HTTP: a worker and its module do not load from `file://`. build.sh fetches three.js (0.160)
once into `web/vendor/`, so the page loads nothing from elsewhere.

- `wasm/`: the `untessellator-web` crate (a workspace of its own), the core and export crates' painting behind a few
  functions exported by name with plain numbers, so the page needs no glue: `input(len)` (where to write the file),
  `paint(tol, face)` (mm; 0: auto), and each output's pointer and length (`glb_*`, `report_*`, `info_*`). The steps
  are the command line's: the tolerances from the mesh's bends, the tolerance game, the painting, the measurements,
  the report (JSON) and the painted mesh (glTF binary, with each corner's deviation and face distances).
- `worker.js`: runs the module off the page's thread, a fresh instance each painting; Cancel ends the worker.
- `index.html`, `app.js`, `style.css`: the page.

The painting runs on one thread (WebAssembly here has none of the CLI's pool), so it takes longer than the CLI's.

## GitHub Pages

`.github/workflows/pages.yml` builds the site (`web/site.sh`: the page, its module, three.js and the one-file page
`untessellator.html`) and deploys it from the latest release, not master: on each release published, or by hand
(Actions > Pages > Run workflow), which deploys the latest release again. A release from before `web/` has no page. Once, in the repository's Settings > Pages, set Source to "GitHub Actions".
The site is then at `https://<owner>.github.io/untessellator-rs/`. `web/site.sh [folder]` builds the same site
locally (default `web/site/`).
