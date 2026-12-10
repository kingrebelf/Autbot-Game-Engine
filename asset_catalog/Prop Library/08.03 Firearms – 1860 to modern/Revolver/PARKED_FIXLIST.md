# Revolver (modern) #20: PARKED fix list (2026-12-10, after three attempts)

**Attempts so far:**
- scripted v1.0 (too boxy);
- gun-forge HD v2.0 (blocky octagonal barrel, slab frame, plastic grey);
- HD round 2 (partial: the hybrid retopology was lumpy, so the frame was rebuilt by hand; close-ups still not AAA).

## Keep (it works)
- **Concept and guide:** `concept/concept.png` (ChatGPT, sight gate clear) and the Moon-Pie guide `out/guide/revolver_modern.glb/.blend` (fit clear, sight line clear).
- **Clips and nodes:** `reload` (cylinder out left on the crane, the ejector star kicks the cases, rounds in, close) and `cycle` (hammer cock and drop, cylinder turn). The crane and ejector nodes are wired, and `hand_r` is carried through.
- **Sights:** the post sits in a 6 mm U notch with a 2.2 mm blade. The manifest points are updated.
- **Material:** blued, dark steel (metallic 1.0, polish via stretched noise in roughness only).
- **Fixes and tools:**
  - a face-area weighted-normal pass on every part;
  - a normal recalculation in `kits/_revhelp.py` prisms;
  - the `tools/rr.py` RR_STYLE=concept rig, with `cmp.py`, `hyb_prep.py` and `quick.py`.
- **Builds:** the round 2 clean kit `tools/kits/revolver_hd2.py` and `out/hd2/revolver_clean.glb` (about 34k tris); the v2.0 package in `package/` (reference only).

## To finish (AAA close-up)
1. **Frame tail and grip:** the junction is faceted and broken-looking. It needs a single clean sculpted transition, the recoil-shield curve and the rear horn.
2. **Grip:** wraparound rubber with finger grooves, full-coverage stipple (not one hex patch), and panel seams. It must not read as a smooth grey blob.
3. **Barrel:**
   - the concept's barrel flats or contours;
   - a deeper underlug and ejector-rod recess;
   - a vent rib with real slots;
   - a ramp front sight with a red insert;
   - a crowned muzzle.
4. **Rear sight:** adjustable leaf with screws, not a box.
5. **Hammer:** a thicker spur with crisp checkering, and the lower tail shaped.
6. **Cylinder:** clean flute ends (no mess), a chamfered chamber mouth, and a ratchet on the rear face.
7. **Surface detail:** side-plate seams, pins and screws through both sides, faint machining marks, and "357" roll marks.
8. **States:**
   - worn: the v2.0 recipe, minus the cylinder cross-line seam;
   - damaged: visible pitting, a dented crown and a grip chip.
9. **Package:** LODs, Autbot, UCX, previews, and the gates (PNG, clip check, reimport).

## Lesson
The Sonnet hand kits plateaued after three tries. The coordinator is asking Ben whether to run a stronger-model test round. The pistol (stage 2), rifle and shotgun are paused until there is a proven HD route.
