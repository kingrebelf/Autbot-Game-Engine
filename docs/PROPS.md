# Props from the prop library

Towns are dressed with real models: benches, lamps, litter bins and post boxes along the streets, a fruit stand before
the grocer's, casks at the pub, pallets and drums behind the factory, barriers and rubble on a building site, cannon at
a town gate. The models come from a library that another project keeps adding to; the engine uses light copies of them.

![Props in towns of 1955, the Middle Ages and 2024](images/props_towns.jpg)

Above: an American town in 1955; below: a medieval town and a western European one in 2024.

## How it fits together

| Part | What it does |
|---|---|
| `rules/architect/props.json` | The catalogue. `props`: which model, what kind of thing it is, the years and regions it belongs to, which way it faces. `rules`: where a kind is put, how often, beside which buildings, trades and wealth. |
| `tools/props/build_pack.py` | Makes the light copies: node transforms baked in, front to -z, foot at y = 0, textures at most 512 pixels. The library is only read. |
| `assets/props/` | The copies and their `index.json`. **Not in the repository**: the engine works without them. |
| `src/architect/props.rs` | Picks and places props while a town is drawn. |
| `src/propmesh.rs` | Loads a model on a side thread when something first sees it, and makes a far version with an eighth of the triangles. |

Without `assets/props` a town keeps its plain kit benches, lamps and pumps and gets only the extra props that are pieces of the engine's own (below). Plans are
the same either way, because props are put down while drawing. A scene that was saved with props shows the plain shape
of a bench or lamp on a machine without the models, and leaves the others out.

## Placing one by hand

`spawn_entity {mesh: "prop:trash_can", position: [12, 0, 30], snap_to_ground: true}` stands a prop up at its real size,
with what one bumps into. The position is its foot and `scale` multiplies its size. `architect_options` lists the ids
with kind, years, regions and size under `props`. Turned by 0 degrees it faces north (-z).

## Making the pack

```text
python3 tools/props/build_pack.py                 # library and catalogue as they are; only what changed is made again
python3 tools/props/build_pack.py --only trash_can,mailbox_us
python3 tools/props/build_pack.py --library "Z:/Game Asset Paks" --out assets/props --size 1024
python3 tools/props/build_pack.py --news          # finished library props that nobody has looked at yet
```

It needs Python 3.9 and Pillow. A prop that the library's queue does not call built is left out. Copy `assets/props`
next to the engine on each machine that should show the props, or point `AUTBOT_PROPS_DIR` at it. `create_game` and
`package_game` take along the props a game uses.

## Adding a prop

Add an entry to `props`:

```json
{"id": "trash_can", "kind": "trash_can", "years": [1900, 2080], "file": "1950s Props/Station Fixtures/Trash Can/trash_can.glb", "turn": 180}
```

- `turn`: degrees about the vertical that bring its front to -z (a model that faces +z needs 180, one that faces +x 90).
- `regions`: leave out for everywhere. A box that says "U.S. MAIL" belongs in `north_america`.
- `pivot: "origin"` keeps the model's own middle (a lamp post with an arm) instead of the middle of its box.
- `solids`: boxes one bumps into, `[x, y, z, half x, half y, half z]` in metres from its foot; `[]` for none.
- `light`: where the lamp hangs. `glow`: how much of its own glow it keeps by day.
- `skin`: another file of the library to take the textures from, for a light model that lost its own.
- `metal`: how much of its colour and shine bare metal keeps (0.3 makes old iron of new steel).
- `tris`: most triangles close by (10,000 if not given). Take the library's LOD1, or LOD2 for small things.

The library has little from before 1850. An entry with `item` and `size` (width, height, depth) instead of `file` stands
one of the engine's own pieces of furniture outside: `{"id": "amphorae", "kind": "amphorae", "years": [-1500, 650],
"item": "amphora_rack", "size": [1.4, 1.7, 0.4]}`. The pieces are listed in `rules/architect/rooms.json`. They need no
model, so every machine shows them; when the library gets the real thing, give it the same `kind`.

Then give its `kind` a rule, unless it replaces a kit shape (`bench`, `street_light`, `pump`). `spot` is one of `kerb`
(every `every_m` metres of street, `urban` for busy streets only), `front`, `side`, `yard`, `forecourt`, `row` (a line
of posts before a building), `square`, `stall` (beside the stalls of a
market), `gate`, `site` and `site_gate` (building sites). `squares` limits a rule for squares to
some kinds of them (`plaza`, `green`, `market_square`, `forum`), so that no fruit stand waits in a park. Nothing is put in a road,
against a door, on steep or wet ground, or into something else.

Several props of one kind for the same time and place are mixed. After a look at the news, note what does not fit in
`tools/props/seen.json`, so that it is not offered again.
