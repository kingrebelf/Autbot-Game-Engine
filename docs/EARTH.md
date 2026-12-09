# The Earth

Autbot Engine can draw the real Earth: the continents, coasts, mountain ranges, sea floor, ice sheets and biomes are
where they are on the real planet, at its real size (radius 6,371 km). The engine's own procedural detail (hills,
rocks, rivers, crags, forests, grass) fills in everything smaller than about 10 km.

![The Earth from the world map tool](images/earth_map.png)

## Play it

- Windows: double-click **Play Earth.bat**. macOS: **Play Earth.command**. Linux: `./play.sh --scene scenes/earth.json`.
- You start in New York, which is built when the scene loads.
- Open the console with the backtick key (or T):
  - `cities` lists the ten cities.
  - `city tokyo` (or `city sao paulo`, `city mexico city`...) takes you there and builds it. The city you were in is
    cleared first: a big city is a few thousand entities.
  - `tp ll <lat> <lon> [alt]` goes anywhere, for example `tp ll 27.99 86.93 2000` for Everest.
  - `F` to fly; flying gets faster with height, all the way to orbit.

| City | Country | Latitude | Longitude | Architect region |
| --- | --- | --- | --- | --- |
| New York | United States | 40.7128 | -74.0060 | north_america |
| Mexico City | Mexico | 19.4326 | -99.1332 | latin_america |
| Sao Paulo | Brazil | -23.5505 | -46.6333 | latin_america |
| London | United Kingdom | 51.5074 | -0.1278 | western_europe |
| Cairo | Egypt | 30.0444 | 31.2357 | middle_east |
| Lagos | Nigeria | 6.4550 | 3.3841 | sub_saharan_africa |
| Mumbai | India | 18.9388 | 72.8354 | south_asia |
| Shanghai | China | 31.2304 | 121.4737 | east_asia |
| Tokyo | Japan | 35.6895 | 139.6917 | east_asia |
| Sydney | Australia | -33.8688 | 151.2093 | north_america (there is no Oceania rule set yet) |

Each city is the architect's modern `city` (`plan_settlement`, see [ARCHITECT.md](ARCHITECT.md)) with the region's
rules, moved to the best ground near the real centre: about 900 buildings around a core 1.5 km across. It is not a
model of the real city's streets.

`city` moves the Earth's spawn site to the city first. Entity and terrain-edit positions are measured from the spawn
site, and that frame stretches shapes badly thousands of km away (see [UNIVERSE.md](UNIVERSE.md#the-site-frame)),
so each city is laid out in a frame of its own. Agents do the same with `define_body {name: "Earth", spawn: [lat, lon]}`
before they build anything far from the current site.

## Maps

`make_map {kind: "world"}` on the Earth marks the ten cities (`cities: false` hides them). The map is drawn from the
same terrain, so it shows the real coastlines.

## How it works

| Piece | Where |
| --- | --- |
| The map: 4096 x 2048 latitude/longitude grid, about 10 km a pixel | `assets/earth/earth_height.png` (16-bit elevation + 11000 m), `assets/earth/earth_cover.png` (biome, relief, land) |
| Reading it, cities, the climate of each biome | `src/earth.rs` |
| The terrain recipe | `procgen::preset("earth")` |
| GPU twin | `earth_sample`, `earth_coast`, `earth_tm` in `shaders/planet.wgsl`; `terrain_height3` in `shaders/terrain.wgsl` |
| The scene | `scenes/earth.json` (Sun, Earth, Moon at real sizes, masses and distances) |
| Rebuilding the map from the sources | `tools/earth/download_tiles.sh`, `tools/earth/build_earth.py` |

Three layer kinds read the map, so any recipe can use it (`set_terrain {body, preset: "earth"}` or your own layers):

- `earth`: the map's elevation in metres above the sea. Amplitude 1 is the real Earth.
- `earth_relief`: how mountainous the land is, 0 (plains) to 1 (high mountains), for masking mountain layers.
- `earth_coast`: keeps the coasts. Land the map calls land (more than `lo` metres above the sea in the map) stays at
  least 2 m above the sea, and sea stays sea, so the detail noise cannot drown the Netherlands or raise islands in
  the Atlantic. Within `lo` metres of the shore the noise draws the coastline, so it is not a row of 10 km straight
  lines.

The `earth` preset is: the map; mountains (eroded, 1,100 m) and alpine ranges (1,700 m) only where the relief says
so; hills, mid-sized relief and detail everywhere; the coast layer; rivers that end where the mountains begin; crags.

Biomes come from the map, not from latitude bands. Each of the 846 ecoregions of RESOLVE Ecoregions 2017 is given the
nearest biome of the engine's library (the rules are in `classify` in `build_earth.py`: the Sahara is `hot_desert`,
the Colorado Plateau `canyonlands`, the Tibetan Plateau `tundra`, Pacific Northwest coastal forests
`temperate_rainforest`, and so on). The climate of a place is then the climate cell of that biome, colder 6.5 C per km
above the map's own height, so the peaks the detail adds get alpine rock and snow. Shores, floodplains, marshes,
mangroves and the alpine zone are placed by the lie of the land as on any planet.

Ice sheets: the elevation tiles carry the rock under the ice in Antarctica and Greenland. The ice is put back with
the plastic ice-sheet profile (thickness grows with the square root of the distance from the ice edge), fitted so
that Greenland's summit comes out near 3,000 m and Dome A near 3,700 m. Floating ice shelves (Ross, Ronne) are sea.

## Accuracy and limits

- Shapes and positions are true to about 10 km: every coastline, island over about 20 km, mountain range, plateau
  and inland sea is in its real place. Smaller things (Manhattan, the Thames, fjords narrower than a pixel) are not:
  the detail there is the engine's own.
- Heights are averaged over a pixel, so peaks come out lower than the real summits before the detail is added
  (Everest stands at about 7,000 m, Mont Blanc at about 3,000 m).
- Rivers are the engine's procedural rivers, not the real ones. Lakes appear where the lake bed is below sea level
  in the data (the Great Lakes, the Caspian); high lakes such as Victoria and Titicaca are dry ground.
- The weather and the seasons are the engine's, not the real ones. One city is built at a time.
- The site frame: yaw 0 is the site frame's north, which is true north only near the spawn site. Use `city` or move
  the spawn (`define_body ... spawn`) before working far away.

## Data and licences

- Elevation: [Terrain Tiles](https://registry.opendata.aws/terrain-tiles/) on AWS Open Data (Terrarium encoding,
  zoom 5). Sources: SRTM, GMTED2010, ETOPO1 and others; © Mapzen, and others (see the registry's attribution list).
- Biomes: RESOLVE Ecoregions 2017, Dinerstein et al. (2017), "An Ecoregion-Based Approach to Protecting Half the
  Terrestrial Realm", BioScience 67(6). Licence CC-BY 4.0.
- City positions and populations: public figures (UN World Urbanization Prospects, 2025 estimates, rounded).

Games made with the engine that ship the Earth map must keep these attributions.
