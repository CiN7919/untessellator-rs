# Meshes for SolidCraft's reports about Reconstruct

Each folder holds `input.stl`, the mesh, and `original.step`, the exact part. The meshes are built from the dimensions in the reports and in SolidCraft's test code (Apache License 2.0); no user's file is here. Every mesh is closed. The STEP files are modelled with `solidcraft-cli` 0.80.0, and their volumes agree with the ones worked out by hand. The two short rows of `sloping_wall` and `round_foot` are one round of the part: the report gives its volume.

The last two columns are `untessellator --solid` on `master` ace68a4: "right" is every face found and the volume within 0.02 %, otherwise how far the volume is off.

| Part | Report | Shape | Faces | Volume, mm³ | Own tolerance | `--tol 0.05` |
|---|---|---|---:|---:|---|---|
| `solidcraft_stack_1` | [#39761](https://github.com/tangency-labs/solidcraft/issues/39761) | stacked cones, 12 steps round | 5 | 1,450.20 | -2.80 % | -2.80 % |
| `solidcraft_stack_2` | [#39761](https://github.com/tangency-labs/solidcraft/issues/39761) | stacked cones, 72 steps round | 4 | 460.04 | right | right |
| `solidcraft_stack_3` | [#39761](https://github.com/tangency-labs/solidcraft/issues/39761) | stacked cones, 16 steps round | 6 | 1,590.91 | right | right |
| `solidcraft_stack_4` | [#39761](https://github.com/tangency-labs/solidcraft/issues/39761) | stacked cones, 36 steps round | 6 | 6,161.01 | right | right |
| `solidcraft_stack_5` | [#39761](https://github.com/tangency-labs/solidcraft/issues/39761) | stacked cones, 24 steps round | 4 | 4,539.84 | -4.45 % | -4.45 % |
| `solidcraft_stack_6` | [#39761](https://github.com/tangency-labs/solidcraft/issues/39761) | stacked cones, 24 steps round | 5 | 41,058.69 | -1.03 % | -1.03 % |
| `solidcraft_stack_1407` | [#39761](https://github.com/tangency-labs/solidcraft/issues/39761) | stacked cones, 48 steps round | 6 | 932.46 | right | right |
| `solidcraft_stack_2889` | [#39761](https://github.com/tangency-labs/solidcraft/issues/39761) | stacked cones, 72 steps round | 5 | 637.89 | right | right |
| `solidcraft_stack_1435` | [#39761](https://github.com/tangency-labs/solidcraft/issues/39761) | stacked cones, 48 steps round | 5 | 308.03 | right | right |
| `solidcraft_stack_2176` | [#39761](https://github.com/tangency-labs/solidcraft/issues/39761) | stacked cones, 72 steps round | 6 | 1,884.10 | right | right |
| `solidcraft_stack_3586` | [#39761](https://github.com/tangency-labs/solidcraft/issues/39761) | stacked cones, 24 steps round | 6 | 19,725.05 | right | right |
| `solidcraft_stack_3985` | [#39761](https://github.com/tangency-labs/solidcraft/issues/39761) | stacked cones, 48 steps round | 6 | 1,269.58 | right | right |
| `solidcraft_stack_4625` | [#39761](https://github.com/tangency-labs/solidcraft/issues/39761) | stacked cones, 16 steps round | 6 | 15,540.17 | right | right |
| `solidcraft_stack_4972` | [#39761](https://github.com/tangency-labs/solidcraft/issues/39761) | stacked cones, 18 steps round | 5 | 15,114.86 | -1.18 % | -1.18 % |
| `solidcraft_stack_4716` | [#39761](https://github.com/tangency-labs/solidcraft/issues/39761) | stacked cones, ends cut from one corner, 32 steps round | 6 | 1,173.18 | right | right |
| `solidcraft_stack_4352` | [#39761](https://github.com/tangency-labs/solidcraft/issues/39761) | stacked cones, ends cut from one corner, 48 steps round | 5 | 278.14 | right | right |
| `solidcraft_stack_4553` | [#39761](https://github.com/tangency-labs/solidcraft/issues/39761) | stacked cones, ends cut from one corner, 48 steps round | 6 | 7,177.70 | right | right |
| `solidcraft_sloping_wall` | [#39152](https://github.com/tangency-labs/solidcraft/issues/39152) | a long sloping wall under a round of two short rows, 48 steps round | 4 | 193,417.16 | -0.14 % | -0.14 % |
| `solidcraft_round_foot` | [#39152](https://github.com/tangency-labs/solidcraft/issues/39152) | a round of two short rows under a long sloping wall, 48 steps round | 4 | 10,417.79 | -1.31 % | -1.31 % |
| `solidcraft_cones` | [#35873](https://github.com/tangency-labs/solidcraft/issues/35873) | stacked cones, 36 steps round | 4 | 2,533.69 | right | right |
| `solidcraft_knob` | [#35873](https://github.com/tangency-labs/solidcraft/issues/35873) | a stepped knob with a stem, 36 steps round | 10 | 4,577.04 | right | right |
| `solidcraft_ball_and_round` | [#35873](https://github.com/tangency-labs/solidcraft/issues/35873) | a shaft, a ball's zone, a round and a thinner shaft, 96 steps round | 6 | 11,032.89 | right | -1.58 % |
| `solidcraft_low_boss_10um` | [#28876](https://github.com/tangency-labs/solidcraft/issues/28876) | a plate with a round boss 0.01 mm high, 64 steps round | 8 | 1,270.50 | right | right |
| `solidcraft_low_boss_25um` | [#28876](https://github.com/tangency-labs/solidcraft/issues/28876) | a plate with a round boss 0.025 mm high, 64 steps round | 8 | 1,271.26 | right | right |
| `solidcraft_low_boss_40um` | [#28876](https://github.com/tangency-labs/solidcraft/issues/28876) | a plate with a round boss 0.04 mm high, 64 steps round | 8 | 1,272.01 | right | right |
| `solidcraft_low_square_boss_25um` | [#28876](https://github.com/tangency-labs/solidcraft/issues/28876) | a plate with a square boss 0.025 mm high | 11 | 1,270.80 | right | -0.03 % |
| `solidcraft_low_square_boss_40um` | [#28876](https://github.com/tangency-labs/solidcraft/issues/28876) | a plate with a square boss 0.04 mm high | 11 | 1,271.28 | right | -0.05 % |
