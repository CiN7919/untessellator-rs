# Examples: extrusions read from the facets, and facets a file repeats

Each folder has the mesh (`.stl`), the result before and after (`-before`, `-after`: `.step` the solid, `.glb` the painting,
a colour a group) and a picture of both. Times are of one run each on a desktop with other work beside it.

| Example | What it is | Before | After | Change |
|---|---|---|---|---|
| [cam](examples/cam) | a cam with a bore | 101 faces, 0.52 s | 7 faces, 0.08 s | `--extrusions` |
| [gear-flanks](examples/gear-flanks) | a gear with involute flanks | 343 faces, 0.64 s | 111 faces, 0.11 s | `--extrusions` |
| [ogee-moulding](examples/ogee-moulding) | a wavy moulding | 53 faces, 0.12 s | 6 faces, 0.16 s | `--extrusions` |
| [ogee-slanted](examples/ogee-slanted) | the same, ends slanted, an elliptical bore | 45 faces, 0.19 s | 8 faces, 0.08 s | `--extrusions` |
| [wing](examples/wing) | a wing section (NACA 2415) | 267 faces, 0.46 s | 4 faces, 0.19 s | `--extrusions` |
| [00000206_000](examples/00000206_000) | a plinth of the annotated set (picture only) | 626 faces, 1.55 s | 271 faces, 0.93 s | `--extrusions` |
| [fender](examples/fender) | a fender's bracket, 268 of its 3679 facets repeats of others | 328 groups, 0.53 s | 92 groups, 0.81 s | repeated facets |
| [pot](examples/pot) | a pot of 215 777 facets, its walls curved both ways | 3351 groups, 68 s | not helped | see below |

Faces are the solid's; every solid above is closed and valid. The fender and the pot are painted only: both meshes are
open, so no solid is made of them.

- **fender:** its curved walls are all arcs, so it has no extrusion to find. What broke its flat faces into pieces were the
  facets its file holds twice and more.
- **pot:** neither change helps it. Its walls bend both ways, and no surface the program fits by itself does that: it would
  need freeform faces found automatically. It is here as the case still open.

To repeat one: `untessellator examples/wing/wing.stl --solid --extrusions -o out`.
