# A: occlusion culling in composites (0.2.2, after chain PR) — notes 12-22 23:55
Where: exec.rs composite() after `planned` is built; new exec/cover.rs decides; graph has the op facts.
Opaque op (all must hold, else unknown = drawn as ever):
- blend Normal, op.opacity==1, !preserve_transparency, matte None (and op is not itself a matte source: those are other nodes), mask None,
  motion None, lighting None, occlusion None, clips empty, quality Best (not Wireframe; Draft samples exact texels: fine but leave out), projection None
  (3D without light/shadow/mblur: later), no bicubic (overshoot -> alpha >1 or <1), blend_gamma==0.
- input: Solid with color.a==1.0, or Image with ImageAlpha::Opaque. Effect output only when every effect says so (new Effect::keeps_opaque(params), default false).
  Blur with Repeat Edge: weights do not sum to exactly 1 in half float -> only if the shader writes a=1 for an opaque input.
- interior = content rect, inset by one footprint (max(1 px, 1 texel)) in input texels, so k==1 exactly; minified: area_sample weighs the edge, alpha = sum of weights/area -> check it is exactly 1 (FLAG_OPAQUE sets a=1 after: ok for images; k=1).
Two levels:
 1. CPU, free: op (any kind reading nothing outside its bounds) whose bounds lie inside one opaque interior above it, with nothing in between that reads the backdrop there -> skip draw. Axis-aligned only. Better still at graph level: its whole node chain (effects, decode?) is then unused -> skip by `needed`.
    Careful: stats/draw tests, comps read by expressions (sampleImage) or layer refs read the node separately (uses count).
 2. depth attachment for partly covered: threshold on covered pixels, not on layer count: estimate shaded px saved = sum(area(bounds ∩ interior above)); enable when saved > ~1 target area (measure). Discrete GPUs: depth is real memory; pool a Depth16/32 of target size.
Ops that read the backdrop (InPlace/Replace) above an opaque interior: they come after in painter's order; the depth test only rejects draws BELOW the interior, so what they read under them is unchanged except below the interior itself = never seen. Fine: an op at depth z rejected iff an interior nearer than z covers the pixel, and that interior overwrites the pixel anyway.
 But Stencil/Silhouette above: they come after too -> unaffected. Stencil below the interior: rejected there; fine.
Batches (#1744, ops 0..n in parts): cull only within a part, or keep depth over parts of the same composite. Start: within the part.
NaN/inf below: 0*inf = NaN today shows; culled -> clean picture. Mention in PR.
#1080's own scene: 10 layers blur+glow -> opaque only if effects declare; check what glow does with alpha (AE: Glow keeps alpha? composite original on top...).
Test: bit equality over all blend modes x {over, under, both sides} x rotation x fractional position x scale(up/down) x opacity .999 x mask x matte x preserve x style x 8/16/32 bpc x parts; 1000 layers timing.
Found: graph.rs culls only layers outside the ROI / with an empty matte; nothing hides layers under an opaque one. `covers()` (graph.rs:5439) already tests "axis-aligned opaque op covers canvas" for adjustment layers: reuse for level 1.
`Effect::transparency().colors == PerPixel` (graph 4343) exists; the new "keeps opacity" fact goes beside it.
