# Asset Manager

The Asset Manager indexes your asset library (local folders, mapped drives, network shares), finds assets by
meaning, spots duplicates, and imports models into the project with the units, up axis, materials, levels of detail,
collision and thumbnail sorted out. Each of these is an agent tool, so an AI agent and the Autbot Studio editor do
exactly the same things.

None of these tools change the world. They read files and write files under the project's `assets/` folder.

![The example cottage, then a scanned-style rock and the levels of detail generate_lods made of it (100%, 25%, 6% of
the triangles), all drawn by the asset_thumbnail rasteriser](images/asset_manager.png)

## In five calls

```text
asset_roots   {add: "\\\\max-ai\\assets", name: "max", licence: ""}
asset_roots   {add: "Z:/Asset Library", name: "nas"}
index_assets  {}                                   -> {job: 1, state: "running", ...}
asset_info    {}                                   -> progress, then {assets: 48210, kinds: {...}}
search_assets {query: "Find weathered American convenience stores, compatible interiors, refrigerated displays, parking lot props and period-appropriate vehicles"}
import_asset  {path: "<a result's path>", generate: {lods: true, collision: "convex", thumbnail: true}}
spawn_entity  {mesh: "<the mesh it returns>", position: [0, 0, 0], snap_to_ground: true}
```

## Roots

`asset_roots` lists, adds and removes the library's folders. They are stored in `assets/asset_roots.json`, which is
machine-specific and not committed.

- A root can be a local folder (`D:/Assets`), a mapped drive (`Z:\Library`) or a UNC share
  (`\\server\share\assets`). Elsewhere the engine refuses network paths over the API; the Asset Manager reads them
  only inside roots you configured yourself. It never writes into a root.
- `licence` and `origin` on a root apply to everything under it unless a file says otherwise (for example a store
  library you bought: `licence: "Synty EULA"`).
- `embeddings_url` turns on embedding search (see below). `blender` sets the Blender executable.

## Indexing

`index_assets` walks the roots in a background thread, so frames keep running. It returns a job id at once;
`asset_info {}` or `index_assets {status: true}` show progress (`files_found`, `processed`, `analysed`, `reused`,
`current`), and `index_assets {cancel: true}` stops it. `wait: true` runs it to the end before replying.

It is incremental: a file with the same size and modified time as last time keeps its record. A big first index is
saved every 2000 files, so an interrupted run resumes where it stopped. `full: true` re-reads everything.

Each asset records:

| Field | What |
| --- | --- |
| `kind` | model, texture, material, animation, audio, music, prefab |
| `format`, `size`, `mtime` | from the file |
| `hash` | xxHash3 of the contents; files over 64 MB are hashed from three 4 MB samples plus their size (`hash_sampled`) |
| `mesh` | vertices, triangles, meshes, materials, texture names, bounds, `size_m`, detected `units` and `scale_to_m` with the reason, `up_axis`, skeleton `bones`, animation `clips` with durations |
| `texture` | width, height, channels, colour type, `pbr_role` guessed from the name (albedo, normal, roughness, metallic, ao, height, emissive, orm, opacity, specular) |
| `audio` | duration, sample rate, channels (WAV; other formats get kind and size) |
| `tags` | words from the folder and file names (camelCase and snake_case split, version and copy noise removed) |
| `licence` | from a licence file beside the asset or in a parent folder, the root's licence, or a known store in the path (Kenney, Quaternius, Poly Haven, ambientCG: CC0; Mixamo; Synty; Megascans; Sketchfab...) |

Formats: glTF and GLB (read from their JSON, so counts and bounds come without decoding buffers), OBJ (+ MTL),
images (PNG, JPEG, TGA, BMP, TIFF, EXR, HDR, WebP, DDS), WAV. FBX records its own `UnitScaleFactor` and `UpAxis`
(binary and ASCII). USD, .blend, DAE, 3DS, STL and PLY are indexed by name, size and sidecars; `import_asset`
converts them through Blender.

The index is one file, `assets/index.jsonl` (a header line, then one JSON record per asset). 100,000 assets load
in about 0.2 s and a search over them takes about 25 ms.

## Searching

`search_assets {query}` works offline:

1. The query is split into words (stop words such as "find", "compatible" and "appropriate" are dropped) and
   stemmed, so refrigerated, refrigerator and refrigerators meet.
2. Each word is widened through a built-in concept table: store = shop = market = convenience = grocery,
   fridge = refrigerator = cooler = freezer, car = vehicle = sedan = coupe, and about 80 more groups, including
   condition (weathered, worn, rusty, abandoned), region (American, British, Japanese) and era words (retro,
   1950s, 80s, medieval, futuristic).
3. Assets are ranked with BM25 over their name (weighted most), tags, folders and metadata (kind, PBR role,
   clip names, rigged), with a bonus for matching more of the query's words. Exact words count more than synonyms.
4. Every result says why it matched: `'cooler' ~ refrigerat in name`, `'american' ~ usa in folder`.

A query with commas, semicolons or "and" is split into **groups**, one per clause. Style words from any clause
(weathered, American, period) carry over softly to all the others, so "period-appropriate vehicles" prefers the
weathered American sedan over a modern coupe. The reply has `groups: [{clause, results}]`, a merged `results` list
and `shared_style`.

`kind` and `filters` narrow the results: `{min_tris, max_tris, has_skeleton, has_animation, licence, origin,
format, root, pbr_role, min_size, max_size}` (sizes are the largest dimension in metres). A query with no words and
only filters lists what matches.

`search_assets {like: path_or_id}` finds similar assets: same kind, shared words, similar size and detail, the same
skeleton or the same texture resolution.

### Embeddings (optional)

If you run an OpenAI-compatible embeddings server (for example llama-server on the Max AI server with an embedding
model), set `asset_roots {embeddings_url: "http://max-ai:8080/v1/embeddings", embeddings_model: "..."}`. The next
`index_assets` embeds each asset's description (kind, name words, tags, clip names) and keeps the vectors in
`assets/index.emb`; afterwards searches blend cosine similarity with BM25 and also return assets found only by
meaning. Off by default. Only plain `http://` endpoints are supported (a LAN server or a local proxy).

## Duplicates

`find_duplicates {root?, kind?}` reports exact duplicates (same content hash and size, with the bytes wasted) and
near duplicates: the same geometry (vertex and triangle counts and size), or the same name apart from copy and
version suffixes (`Crate_02 (1)`, `barrel_v2`) with a similar file size or the same texture resolution.

## Importing

`import_asset {path, dest?, name?, scale?, units?, up_axis?, generate?, compress_textures?, overwrite?}` copies or
converts an asset into `assets/imported/<name>/` and returns a mesh path that `spawn_entity` accepts.

- **glTF and GLB** are copied with their external buffers and images (file names made safe). Nothing inside is
  re-encoded: skins, animations and materials stay as they are.
- **OBJ** becomes a GLB: one mesh per material, MTL colours baked into vertex colours (the engine draws vertex
  colours), `map_Kd` and normal maps copied and referenced.
- **FBX, USD, .blend, DAE, 3DS, STL, PLY** are converted to GLB by Blender in the background
  (`blender -b --python-expr ...`, +Y up, metres). Blender is found from `asset_roots {blender}`, `AUTBOT_BLENDER`,
  PATH or the usual install folders; without it the reply says "needs Blender".
- **Units.** `scale` or `units` (`m`, `cm`, `mm`, `in`, `ft`) win. Otherwise: units written in the name
  (`chair_cm`), FBX metadata (applied by Blender), or the size: a chair, crate, car or other known object more than
  12 units across, an unnamed prop over 120 units, or a building over 1500 is read as centimetres (a chair 90 units
  tall becomes 0.9 m); a hundred times beyond that, as millimetres. The reason is recorded.
- **Up axis.** `up_axis` (`z`, `-z`, `x`, `-x`, `-y`) rotates the model so its up becomes +Y. glTF is +Y by
  definition.
- The fix is a new root node holding the scale and rotation; the source's own nodes are untouched.
- **Materials** are written in a neutral description (name, base colour, metallic, roughness, emissive, alpha
  mode, double-sided, textures by role) for whichever PBR pipeline the engine grows.
- **Texture compression.** `compress_textures: true` writes a DDS with mipmaps next to each external texture:
  BC5 for normal maps, BC7 (sRGB for colour and emissive) for the rest. Virtual texturing and streaming are out
  of scope here.
- `generate: {lods: true | [ratios], collision: "box" | "convex" | "convex_decomp" | "trimesh", thumbnail: true | size}`
  runs the tools below on the import.
- An `<name>.asset.json` sidecar records the source path and hash, licence, scale and reason, up axis, size in
  metres, triangles, materials, LODs, collision and thumbnail.

## Levels of detail, collision, thumbnails

- `generate_lods {path, levels? | ratios?, out?}` simplifies with meshoptimizer (vertices with the same position
  and colour are welded first so seams can collapse; the sloppy simplifier takes over if topology blocks the
  target) and writes `<name>_lod1.glb`, `_lod2.glb`... Each level reports its triangles, the ratio achieved, the
  error and `screen_size`: switch to that level when the object covers less than that fraction of the screen height.
- `generate_collision {path, kind?, max_hulls?, resolution?, out?}` writes `<name>.collision.json`: a `box`
  (centre and half extents), one `convex` hull, a `convex_decomp` (V-HACD from parry, several hulls for concave
  things such as an L-shaped counter) or a `trimesh` (welded triangles, for static scenery).
- `asset_thumbnail {path, size?, refresh?}` draws a model with a small CPU rasteriser (z-buffer, Lambert shading
  with a key and a fill light, vertex and base colours, a 3/4 view from above, 2x supersampled, transparent
  background) or scales a texture down, and caches the PNG in `assets/thumbs/`. Over MCP it comes back as an image.

## Skeletons

`check_skeleton {a, b}` compares the skeletons of two glTF/GLB files (or the bone names the index recorded for an
FBX) for retargeting animations. Bone names are mapped to a common humanoid set across Mixamo (`mixamorig:LeftUpLeg`),
UE5/UE4 and Quaternius (`thigh_l`, `spine_01`), Rigify (`DEF-thigh.L`, `DEF-f_pinky.01.L`), 3ds Max Biped
(`Bip01 L Thigh`) and plain or Unity-style names (`LeftUpperLeg`, `Hips`). The reply has the rig types, exact name
matches, the bone mapping, bones missing on either side (and which of them every humanoid clip needs), unmapped
bones and hierarchy differences, `compatible` and advice. Rest poses (A-pose against T-pose) are not compared.

## Licences

`asset_license {path}` tells where an asset came from and under which licence, and from what (`record`,
`licence_file`, `root`, `known_store`, or `unknown` with advice). `asset_license {path, set: {licence, origin,
author, source, notes}}` records it in `assets/licences.json` (the library itself is never written); a record on a
folder covers everything under it. Imports copy the licence into their sidecar.

## Files

| File | What | In git |
| --- | --- | --- |
| `assets/asset_roots.json` | roots and settings | no (machine-specific) |
| `assets/index.jsonl`, `assets/index.emb` | the index and embeddings | no |
| `assets/thumbs/` | cached thumbnails | no |
| `assets/imported/` | imported assets | no (commit the ones a game ships) |
| `assets/licences.json` | licence records | yes |

`AUTBOT_ASSETS_DIR` moves all of these to another folder.

## Limits

- FBX, USD and .blend geometry statistics come only after conversion; indexing records their size, name, sidecars
  and FBX units.
- Only WAV audio gets duration and rate.
- Embeddings need an `http://` endpoint; HTTPS is not supported by the built-in client.
- LODs are written with baked vertex colours (what the engine draws), not with the source's textures.
- Generating LODs, collision and thumbnails runs in the calling frame; a mesh with millions of triangles takes a
  moment. Indexing is the only background job.
