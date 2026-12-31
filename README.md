# Examples: freeform faces and extrusions read from the facets, and facets a file repeats

Each folder has the mesh (`.stl`), the result before and after (`-before`, `-after`: `.step` the solid, `.glb` the painting,
a colour a group) and a picture of both. Times are the painting's, medians of three runs in turn on a
desktop with other work beside it, so approximate.

| Example | What it is | Before | After | Change |
|---|---|---|---|---|
| [cam](examples/cam) | a cam with a bore | 101 faces, 0.59 s | 7 faces, 0.08 s | `--extrusions` |
| [gear-flanks](examples/gear-flanks) | a gear with involute flanks | 343 faces, 0.74 s | 111 faces, 0.12 s | `--extrusions` |
| [ogee-moulding](examples/ogee-moulding) | a wavy moulding | 53 faces, 0.13 s | 6 faces, 0.18 s | `--extrusions` |
| [ogee-slanted](examples/ogee-slanted) | the same, ends slanted, an elliptical bore | 45 faces, 0.21 s | 8 faces, 0.08 s | `--extrusions` |
| [wing](examples/wing) | a wing section (NACA 2415) | 267 faces, 0.56 s | 4 faces, 0.21 s | `--extrusions` |
| [00000206_000](examples/00000206_000) | a plinth of the annotated set (picture only) | 626 faces, 1.82 s | 271 faces, 0.93 s | `--extrusions` |
| [fender](examples/fender) | a fender's bracket, 268 of its 3679 facets repeats of others | 328 groups, 0.83 s | 92 groups, 0.88 s | repeated facets |
| [pot](examples/pot) | a pot of 215 777 facets, its walls curved both ways | 3348 groups, about 77 s | 604 groups, about 46 s | `--patches` |

Faces are the solid's; every solid above is closed and valid. The fender and the pot are painted only: both meshes are
open, so no solid is made of them.

- **fender:** its curved walls are all arcs, so it has no extrusion to find. What broke its flat faces into pieces were the
  facets its file holds twice and more.
- **pot:** its walls bend both ways, so no plane, cylinder, cone, sphere or torus holds one of them whole. With `--patches`
  they become B-spline surfaces, most of them one each: 135 of the 604 groups cover 99 % of the pot. One of the inner walls
  is in 34 pieces, and most of the small groups are in the four inner bottom corners (336), where the mesh folds back on
  itself, and round the hole in the bottom (63).
  `pot-below.png` shows it from below, `pot-close.png` a corner close up,
  `pot-inside.png` and `pot-floor.png` the inside and the floor.

To repeat one: `untessellator examples/wing/wing.stl --solid --extrusions -o out`, or
`untessellator examples/pot/pot.stl --patches -o out`. Each option is in its own pull request:
[#87](https://github.com/romanjumper/untessellator-rs/pull/87) `--extrusions`,
[#88](https://github.com/romanjumper/untessellator-rs/pull/88) repeated facets,
[#91](https://github.com/romanjumper/untessellator-rs/pull/91) `--patches`.
