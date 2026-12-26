# Simulated planets

A planet with the terrain preset `simulated` is not drawn from noise. It is made, once, by a simulation of how land comes to be, and the terrain, the rivers, the lakes and the biomes are all read from what comes of it. The same seed always gives the same planet.

```json
{"method": "set_terrain", "params": {"body": "Terra", "seed": 42, "preset": "simulated", "biomes": "all"}}
```

On the console: `planet simulate 42`, then `planet report` and `planet find harbour`. The scene `scenes/genesis.json` (Play Genesis.bat, Play Genesis.command) starts on one.

## What is simulated

1. **Plates** ([src/geology.rs](../src/geology.rs)). A dozen or two rigid plates each turn about a pole of their own. Where two close, mountains rise: a wide range with a plateau where continents meet, a coastal range with a trench off it where sea bed goes under a continent, an arc of islands where it goes under sea bed. Where they part there is a ridge in the ocean or a rift valley on land. An older set of plates leaves worn ranges inside the continents.
2. **Wind and rain.** Trade winds, westerlies and polar easterlies carry water from the seas over the land. It rains out near the equator, along the middle latitudes and where the air climbs a range. The far side of a range is dry, and so are the subtropics and the middle of a large continent.
3. **Erosion.** The land rises while rivers cut it down, in proportion to its slope and to the square root of the water that comes down it (the stream power law), on grids from 2 km to 500 m a cell for a planet of 320 km radius. This gives branching valleys and sharp divides.
4. **Lakes and rivers.** Hollows left by ice and rifts fill to the brim and spill, or, where more water dries up than runs in, to where the two are equal: a salt lake without an outlet. Every river runs downhill from its springs to the sea or to such a lake, and is as wide as its water asks for (Leopold and Maddock's rule).

The result is a map of 4096 x 2048 cells. The terrain reads the land through it as a smooth surface, adds what is smaller than a cell with ordinary layers (mountains where the map is rugged, hills, crags), and carves the rivers through as shapes of their own, so a river 5 m wide runs through cells of half a kilometre. Along the water a small noise bends its line by a metre or two, narrows it and makes its banks steep in one place and flat in the next. Climate and biomes take temperature and moisture from the same map, and ground beside a river is wetter than the land around it.

Making a planet takes 20 to 40 seconds and uses every core. The map is kept in `cache/planets/` beside the executable (about 75 MB each, the twelve newest stay), so the next start takes about two seconds. `AUTBOT_CACHE_DIR` moves the folder and `AUTBOT_TEXTURE_CACHE=0` turns it off.

## Rules

`geology` in `set_terrain` or `define_body` says how the planet was made. Every field is optional and changes only what it names.

| Field | Default | Meaning |
|---|---|---|
| `ocean` | 0.62 | Share of the planet under the sea, 0.02 to 0.98 |
| `plates` | 0 | Number of plates, 2 to 60 (0: the seed's own, 13 to 19) |
| `uplift` | 1 | How fast mountains rise, 0 to 4 |
| `age` | 1 | How long rivers have worn the land, 0.1 to 3: low is young and sharp, high old and rounded |
| `rain` | 1 | Rainfall, 0 to 5: more means wider rivers, deeper valleys and more forest |
| `warmth` | 0 | Warmth added everywhere, -0.8 to 0.8, on a scale where pole to equator is 1 |
| `contrast` | 1 | How much colder the poles are, 0 to 2 |
| `lakes` | 1 | How many lakes, 0 to 4 |
| `features` | none | Land forms asked for by hand |

### Land forms by hand

A feature is a path of `[latitude, longitude]` places (one place is a spot), a width in km and a strength. It goes into the simulation as uplift, crust or rain, not onto the finished land, so rivers find their way out of a range you asked for and its lee side turns dry.

```json
{"method": "set_terrain", "params": {"body": "Terra", "geology": {"ocean": 0.7, "features": [
  {"kind": "land", "path": [[10, 20]], "width_km": 180, "strength": 1.5},
  {"kind": "range", "path": [[20, 10], [5, 22], [-6, 30]], "width_km": 35},
  {"kind": "lake", "path": [[12, 30]], "width_km": 25}
]}}}
```

| Kind | What it does |
|---|---|
| `range` | A mountain range along the path |
| `rift` | A sunken valley along the path, often with long lakes |
| `land` | Land raised out of the sea: a continent, a bridge, an island |
| `sea` | Land sunk under the sea: a gulf, a strait |
| `plateau` | High level country |
| `plain` | Low level country |
| `lake` | A hollow that fills if the climate gives it the water |
| `rain` | More rain than the climate gives (a negative strength: less) |

## Finding your way

- `planet_report` lists the continents, ranges, longest rivers (source, mouth, length, width) and biggest lakes with their places, and the climate in numbers. With `map` it saves a picture: `land`, `height`, `plates`, `uplift`, `rain`, `temperature`, `moisture`, `relief` or `rivers`.
- `find_places` finds the best places of a kind: `peak`, `pass`, `river`, `river_mouth`, `confluence`, `waterfall`, `lake`, `coast`, `harbour`, `valley`, `plain`, `island`. Narrow it with `lat`, `lon`, `within_km`, `height`, `temperature` and `moisture`.

```json
{"method": "find_places", "params": {"kind": "confluence", "count": 3, "temperature": [0.5, 0.8], "moisture": [0.4, 0.8]}}
```

## In a recipe

The preset is an ordinary recipe with a `geology` block, so it can be changed layer by layer (`procgen_presets` shows it). In such a recipe the layer kinds `earth`, `earth_relief` and `earth_coast` read the simulated map, and two more are there:

- `geo_river` (op `river`) carves the rivers and lakes and gives them their water.
- `geo_open` is a mask: 0 on a valley's floor, in a lake and on the lowest coast, 1 on open ground. Use it to keep hills out of the rivers' way.

## Limits

- One simulated planet is drawn from its own map at a time (the nearest). A second one in the same system is drawn with the first one's map until you come closer to it.
- Rivers narrower than about 1.5 m are left to the terrain's gullies. Rivers end at 82 degrees of latitude.
- On a planet of Earth's size a cell is 10 km, so valleys are as coarse as that. Planets up to about 1,000 km in radius look best.
- River deltas and tributaries of the noise rivers ([PROCGEN.md](PROCGEN.md#rivers)) are not used here.
