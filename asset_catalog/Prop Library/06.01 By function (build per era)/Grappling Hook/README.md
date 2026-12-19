# Grappling Hook

- Catalog entry: rope, grappling hook [ANIM]
- This item: grappling hook [ANIM]  (section 6.1 By function (build per era))
- Priority: P2   Build wave: 3   Queue position: 190 of 765
- Animated: yes, animations come later (props first)
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT v1.2 (2026-12-19). Modern, generic, no brands; concept by ChatGPT. Three pieces: a black anodised folding grappling hook (four J-hook tines on hinge pins with a sliding lock collar, 10 mm orange braided rope on an eye splice with whipping), a forged 4-prong boarding grapnel lying on its side with a chain leader and 3-strand rope, and an orange pistol-style rescue line-launcher with a side line drum, wrist lanyard and a 3-tine grapple projectile (also as a separate deployed projectile). Animated: glTF clips deploy, fold, idle_open and idle_folded on the folding hook tines and collar and on the projectile tines (tines rotate about 90 degrees; the exported rest pose is folded). Clean and worn pass (worn: anodising worn to silver on edges and tips, mud on tips, crevice corrosion on the forged steel, scuffed launcher). Damaged states (bent and snapped tine with a cut rope, broken prong and open chain link, cracked drum window, split housing and spilled line) are accepted: placeholder quality, revisit. Known weak spot: the launcher grip is blocky and the housing sides plain, revisit.

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
