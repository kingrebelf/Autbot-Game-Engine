# Wall Light (modern) PARKED fix list (2026-12-10, after v1.2, round 3 final)

The approved base is **clean** (unlit and lit). Keep its geometry, materials and light setup as they are.

To finish worn and damaged:
1. **Worn hood:** build the wear from a hand-painted or ChatGPT-made worn texture sheet for the hood (UV-mapped, sharp), not procedural chips. The v1.2 chips read as round polka dots.
   - Wear should sit on the edges: thin rubs on the front rim and the lug rims.
   - Chalking should be fine and directional, not cloudy.
2. **Flies:** small (5-8 mm), dark, few, and sitting in the lower lip of the diffuser. The v1.2 flies are oversized eye-shaped stickers.
3. **Gravity streaks:** real thin streaks running down from under the lugs and the cable gland onto the housing and the wall plate.
4. **Damaged:** rebuild it on the new worn base and keep the cracks, the hole and the torn guard.
5. **Pipeline:** `render.py` must write PNG. The fix to stop quality-72 JPEG renders is in v1.2.
