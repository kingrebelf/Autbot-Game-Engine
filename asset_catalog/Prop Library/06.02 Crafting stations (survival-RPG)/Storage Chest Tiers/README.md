# Storage Chest Tiers

- Catalog entry: storage chest tiers
- This item: storage chest tiers   (section 6.2 Crafting stations (survival/RPG))
- Priority: P2   Build wave: 3   Queue position: 207 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT v1.2 (2026-12-20). Modern survival base storage in three upgrade tiers, generic, no text or numbers (painted 1/2/3 bar tier marks only); concept by ChatGPT. Pieces, each with a clean open variant showing contents: Tier 1 scrap wood crate chest of mismatched planks with leather strap hinges, rope end handles and a turn-button latch; Tier 2 reinforced footlocker in faded olive paint with steel corner guards, bands, riveted hinges, drop handles and a hasp with padlock (open: lid on a stay, tray of tools); Tier 3 welded dark grey-blue steel strongbox with crisp plate edges, weld seams, gas struts, a spoked handle lock, chunky feet, grab handles and a lid seal (open: shelf, ammo-style boxes and a jerrycan). Not animated; lids, handles, padlock and lock handle are separate nodes with pivots; sockets include lid_hinge and storage_volume. Clean and worn pass (worn: greyed planks, frayed rope and cracked straps on T1; edge-worn paint strips, rusted rivets and grime on T2; chipped edges, rust streaks and dust on T3). Damaged states (T1 smashed planks with a hole and split lid; T2 torn hinge with crooked lid, crushed corner and broken-off padlock; T3 pried lid with crowbar, snapped strut and scorched lock) are accepted: placeholder quality, revisit. Known weak spots (revisit): T1 and plywood grain reads as soft regular ripples; T3 worn edge wear is noisy and silvery; T2 bare-wood strips are uniform.

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
