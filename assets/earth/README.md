# Earth map

`earth_height.png` and `earth_cover.png` are the Earth map read by `src/earth.rs` (see docs/EARTH.md for the format).

- Elevation: Terrain Tiles on AWS Open Data (https://registry.opendata.aws/terrain-tiles/), Terrarium encoding, zoom 5.
  Sources SRTM, GMTED2010, ETOPO1 and others; © Mapzen, and others. Ice sheets added with a plastic ice profile.
- Biomes: RESOLVE Ecoregions 2017, Dinerstein et al. (2017), BioScience 67(6). CC-BY 4.0.

Rebuild: `tools/earth/download_tiles.sh` then `python3 tools/earth/build_earth.py <tiles> <ecoregions> <out-prefix>`.
