# Puppet (操控)

How After Effects 26.2.1's Puppet effect (`ADBE FreePin3`) deforms a layer and
what a project keeps of it. Measured in AE: a layer whose color says where each
pixel comes from (32 bpc), read back with `sampleImage`, for pins moved, turned
over, bent and folded; the project files read chunk by chunk. BAE's drawings
agree with AE's to one level of 255 for Position pins; Bend, Advanced and
Overlap pins differ in some 30 pixels at the outline. The Legacy engine has its
own section.

### AE-PUP-001 · The Advanced engine

- The mesh (triangles over the traced outline, every pin a vertex) follows its
  pins by linear blend skinning:
  `v' = sum over pins j of w_j(v) * (A_j (v - p_j) + q_j)`, `p_j` where the pin
  rests.
- `w_j` are bounded biharmonic weights (Jacobson et al. 2011): least
  `w^T L M^-1 L w` with `w_j` 1 at its pin and 0 at the others, 0 to 1
  elsewhere; `L` the cotangent Laplacian, `M` the Voronoi areas; then divided
  by their sum. (BAE's agree with AE's to 0.0001.)
- A Position pin gives `q_j`, its Position. A Bend pin gives `A_j`, its Scale
  times its Rotation. An Advanced pin gives both. Starch pins (Pin Type 2) act
  as Position pins. What is not given is found (Jacobson et al. 2012, fast
  automatic skinning transformations): least
  `sum over triangle edges of cot/2 * |edge' - R edge|^2`, the rotations `R`
  shared by groups of triangles. In turn the unknowns are solved for given
  `R`, starting from none, and the best `R` for those.
- Triangles are grouped by their weights: two groups per pin, one for a single
  pin. (AE's grouping is k-means-like; BAE's own differs for an eighth of the
  triangles, which moves the picture by some tenths of a pixel. Meshes from AE
  bring theirs.)
- Mesh Rotation Refinement is how often this goes round, but not one to one:
  | Value | 1–8 | 9 | 10 | 11 | 12 | 13 | 14 | 15 | 16 | 17 | 18 | 19 | 20 |
  |---|---|---|---|---|---|---|---|---|---|---|---|---|---|
  | Rounds | same | 10 | 11 | 13 | 14 | 17 | 21 | 26 | 36 | 54 | 87 | ~150 | until still |

### AE-PUP-002 · What covers what

- Each traced outline with a pin has its own mesh. A later mesh covers the
  ones before it (their order in the project), and an Overlap pin does not
  change that: it only sorts its own mesh.
- Where the mesh folds over itself, what rests further right covers what rests
  further left, whatever the order of pins or triangles.
- An Overlap pin takes the triangles with a corner closer than Extent to it,
  measured along the mesh's edges from the corners of the triangle it is in,
  before (In Front > 0) or behind all others. How large In Front is makes no
  difference with one pin (-0.01 is as good as -80).
- What is transparent in front shows what is behind.

### AE-PUP-003 · The mesh

- Expansion `e` moves the outline out by `1.5 e` pixels.
- Density 1, 5, 10, 12 gave 28, 54, 235, 2026 triangles for 200 × 100 pixels.
  It goes by mesh, not by area: 10 gave 192 triangles for each of two 90 × 100
  outlines in one layer.
- On Transparent changed nothing in the Advanced engine.

### AE-PUP-004 · In a project

`engv` 2 stands between the effect's `tdmn` and `sspc`. Without it AE takes a
project whose Puppet Engine is not set for the Legacy engine's.

The effect's group `ADBE FreePin3 ARAP Group` has (numbers big-endian):

- `fpol`: the outlines. `u32` count, then per outline `02 00`, `f32` top, left,
  bottom, right, `u32` number of points, and the points as `f32` x, y pairs:
  a closed Bezier path, vertex, out handle, in handle and so on, in layer
  pixels.
- `ADBE FreePin3 Mesh Group`, per mesh an `ADBE FreePin3 Mesh Atom` followed by
  its own `menv`, `PEvr`, `PEsz`, `PEdt`. In the atom:
  - `fpms`: the mesh's outline as above, but with `02 01` its points in shares
    of its bounds, and these in shares of the layer's size (in pixels for shape
    and text layers, which have no source); `ad0beb0a`, `u32` 1, `20`, `u32`
    number of vertices, `f64` x, y pairs in shares of the longer side of the
    layer (of the comp for shape and text layers), `u32` number of triangles,
    `u32` corners, a zero byte;
  - `ADBE FreePin3 Mesh Tri Count`, `… Mesh Tri Density`, `… Mesh Expansion`;
  - `ADBE FreePin3 PosPins` with a `PosPin Atom` per pin: Vtx Index (its vertex;
    -1: on no mesh, AE ignores it), Type (1 Position, 2 Starch, 3 Bend,
    4 Advanced), Position (shares of the layer's size), Scale, Rotation;
  - `ADBE FreePin3 HghtPins` (Overlap: Position, InFront, Extent) and
    `ADBE FreePin3 StarchPins` (the Legacy engine's, AE-PUP-005).
- `PEdt`, what the Advanced engine worked out: `0ad0beef`, `u32` 2, `01`,
  `u32` 0, `u32` numbers of vertices, edges, pins, groups; vertices (`f64`
  pairs, layer pixels); per pin the vertices' weights (`f64`); the pins' places;
  the edges, three per triangle, as `u32` pairs, group by group, and their
  weights (`f64`); where each group starts, and the end (`u32`); then each
  pin's kind (1 Position, 0 Starch, 2 Bend, 3 Advanced) and places again.

When `PEdt` is empty (30 bytes, no mesh) AE makes the mesh anew from the
outline in `fpms`, the pins on its vertices and the Density, and `PEdt` with
it: a makeshift mesh with the pins on it is enough. It does nothing with an
empty `fpms`. In shape and text layers the
effect works in composition pixels.

### AE-PUP-005 · The Legacy engine

As-rigid-as-possible shape manipulation (Igarashi et al. 2005), one pass. AE's
drawings read back agree to 0.0001 px (median; up to 0.4 px on triangle edges,
where AE blends).

- The mesh does not depend on the pins. A pin holds the vertex closest to it
  and moves it by as much as its Position is from where it was placed.
- Step 1: least `|o - i - a (j - i) - b perp(j - i)|^2` over every triangle and
  each of its corners `o` across from the edge `i j`; `a`, `b` where `o` rests
  beside that edge. The held vertices are given.
- Step 2: each triangle's best rotation `R` from rest to step 1 (about its
  centre), then least `|(j - i) - R (j - i at rest)|^2` over every triangle's
  edges, the held vertices given.
- Each triangle weighs 1 in both. Starch pins stiffen the ones around them:
  the weight is `100 * Amount / 3` for each corner closer than Extent (along the
  mesh's edges, as for Overlap pins), summed over all Starch pins, at least 1
  and at most 10000. A negative Amount takes away from the others.
- One pin moves its mesh as it is; a mesh without pins stays.
- Pin Type, Rotation, Scale, Mesh Rotation Refinement and On Transparent do
  nothing here.
- Expansion `e` moves the outline out by `e` pixels, not `1.5 e`.
- In a project: `Mesh Tri Count` instead of Density (350 when left out; Density
  is about a 35th of it); a pin's `Vtx Offset` is from where it was placed to
  its vertex, both coordinates in shares of the layer's longer side;
  `ADBE FreePin3 StarchPins` has a `StrchPin Atom` per Starch pin (Position,
  Amount, Extent; 100 and 25 when made by a script); only `menv` 0 follows the
  Mesh Atom. AE uses the mesh in `fpms` as it is and does not make it anew.

### AE-PUP-006 · In expressions

`effect("Puppet").arap.mesh("Mesh 1").deform("Puppet Pin 1").position`; every
group can also be called with a name (AE's in the UI language or in English), a
match name or a number.

| Group | Numbers | Expression names |
|---|---|---|
| the effect | 4 is `arap` | `arap` |
| `arap` | 1 Auto-traced Shapes, 2 Mesh | `mesh` |
| a mesh | 1 Mesh, 2 Triangles, 3 Density, 4 Expansion, 5 Deform, 6 Overlap, 7 Starch | `triangles`, `density`, `expansion`, `deform`, `overlap`; Starch has none |
| a Deform pin | 1 Vertex Offset, 2 Vertex Index, 3 Pin Type, 4 Position, 5 Scale, 6 Rotation | `pinType`, `position`, `scale`, `rotation` |
| an Overlap pin | 1 Position, 2 In Front, 3 Extent | `position`, `inFront`, `extent` |

What the UI hides is counted but undefined: Triangles and Starch with the
Advanced engine, Density with the Legacy one, Scale and Rotation of Position
and Starch pins, a pin's vertex always. Pins count from the top of the
Timeline (the latest first). A pin's name must be the one it has: AE does not
translate it (BAE does, so that its own names work in both languages).
