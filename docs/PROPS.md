# Props from the prop library

Towns are dressed with real models: benches, lamps, litter bins and post boxes along the streets, a fruit stand before
the grocer's, casks at the pub, pallets and drums behind the factory, barriers and rubble on a building site, cannon at
a town gate. The models come from a library that another project keeps adding to; the engine uses light copies of them.

![Props in towns of 1955, the Middle Ages and 2024](images/props_towns.jpg)

Above: an American town in 1955; below: a medieval town and a western European one in 2024. Rooms are furnished from the
same library ([below](#rooms)).

## How it fits together

| Part | What it does |
|---|---|
| `rules/architect/props.json` | The catalogue. `props`: which model, what kind of thing it is, the years and regions it belongs to, which way it faces. `rules`: where a kind is put, how often, beside which buildings, trades and wealth. |
| `tools/props/build_pack.py` | Makes the light copies: node transforms baked in, front to -z, foot at y = 0, textures at most 512 pixels. The library is only read. |
| `assets/props/` | The copies and their `index.json`. **Not in the repository**: the engine works without them. |
| `rules/architect/props_indoor.json` | The same for rooms: models, and what they stand for. |
| `src/architect/props.rs` | Picks and places props while a town is drawn. |
| `src/architect/props/indoor.rs` | The same for the rooms of a building. |
| `src/propmesh.rs` | Loads a model on a side thread when something first sees it, and makes a far version with an eighth of the triangles. |

Without `assets/props` a town keeps its plain kit benches, lamps and pumps and gets only the extra props that are pieces of the engine's own (below). Plans are
the same either way, because props are put down while drawing. A scene that was saved with props shows the plain shape
of a bench or lamp on a machine without the models, and leaves the others out.

## Rooms

A room is planned as ever: what stands where, how big it is and how much space it needs before it. While it is drawn, a
planned piece may be replaced by a model of the library, some cupboards get a suitcase or a box on top, and things that
no plan speaks of (a radiator under the window, a jukebox in the bar, a tool chest in the garage) stand along the walls
where there is space to spare. `rules/architect/props_indoor.json` has four lists:

- `props`: the models, written like those of the streets. `body: [w, h, d]` is the part that counts, for the fit and for
  what one bumps into, where something sticks out of it (the open drawer of a desk, the chairs round a table). `base: 0`
  keeps a thing that hangs on a wall as high as the library has it.
- `swaps`: `items` of the plan, the models to `use` for them and the `chance` that one is used. A model fits if width,
  height and depth are within 15% of the plan at a scale of 0.9 to 1.1. `least` and `tall` widen that: the smallest part
  of the planned size, and the greatest height. A piece keeps its place with its back on the same wall (`middle`: in the
  middle of its place), and its solid box never leaves the planned footprint. One that is higher than planned is not used
  before a window. A room gets one model for all pieces of a kind, or a new choice for each with `mixed`.
- `tops`: small things `on` a planned item or a model.
- `extras`: things along the walls; `at: "window"` puts them under one. They keep clear of furniture and the space before
  it, of doors and of windows that they would hide, and are left out where there is no such place.

`rooms`, `not`, `tiers`, `buildings` and `regions` narrow a rule; the years are those of the models. Everything follows
from the seed of the building, so a house looks the same at each visit and its neighbour different. The models are loaded
on the thread that draws the interior, appear together with the other furniture, and get no rain or snow.

`cargo test --release -- --ignored --nocapture how_often` lists, for the pack of this machine, how many triangles each
model has close by and what it is used for in all buildings of all eras.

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
- `parts`: more files to put with the first, each with `at` (metres), `turn`, `tip` and `roll`. `tip` lays a model on its back, `roll`
  on its side. `hide` names nodes of the file to leave out (the wet mortar in a hod).
- `fade`: how much of the strength of its colours it keeps (0.6 calms down bright orange pine).
- `atlas`: for a model stored without textures, the start of their names (`..._albedo.jpg`, `_orm.jpg`, `_normal.jpg`).
- `texture`: textures of at most so many pixels, where 512 are too few.
- `tris`: most triangles close by (10,000 if not given, 5,000 in rooms). Take the library's LOD1, or LOD2 for small things.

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
