# Working in Autbot Engine (for AI agents)

This file is the short briefing. `CLAUDE.md` is an identical copy. The guide with worked examples is
[docs/AGENT_API.md](docs/AGENT_API.md); every tool with its parameters is in
[docs/tools-reference.md](docs/tools-reference.md), which is generated from the engine.

You control a running game engine through 429 tools. They are available three ways, with the same names and
parameters: as MCP tools (`autbot mcp`), over HTTP (`POST http://127.0.0.1:7777/rpc` with
`{"method": ..., "params": {...}}`), and from a shell (`autbot call <tool> '{...}'`). A person may be playing
in the same engine while you work: you share one world and one camera.

## First steps
1. `describe_engine`: conventions, every tool by category, console commands, settings, species, the scripting
   API and the current state. `describe_tool {name}` gives one tool's full schema.
2. `get_state`: which body the player is on, position, latitude and longitude, mode, FPS, streaming status.
3. `screenshot` to look. Pass `x`, `z` (and optionally `y`), or `body`, `lat`, `lon`, `alt`, plus `yaw`/`pitch`
   or `look_at`, to place the camera first. It waits for streaming to finish and returns the image.

Every tool checks its parameters and says what is wrong, including a "did you mean" for misspelled names.

## Conventions
- **The world is a star system** of spherical bodies (`list_bodies`): the star Helion, the home planet Terra
  (radius 320 km: climate bands from rainforest and deserts to ice caps, oceans and continents, the spawn in a
  temperate forest), its moon Selene (radius 60 km, airless) and the desert planet Rust (radius 192 km).
- **Site frame.** Positions are metres in the local frame of a body's spawn site: `x` east, `z` south (both measured
  along the surface), `y` = height above the body's datum radius. Near the site it behaves like a flat world with
  +Y up; far away the frame follows the curve of the planet. Sea level on Terra is `y = 40` (the `water_level` setting).
- **Planet-wide placement** uses `body`, `lat`, `lon` (degrees) and `alt` (metres above the ground), for example
  `screenshot {lat: 0, lon: 0, alt: 1400000, pitch: -89}` for a view of the whole globe.
- Entities, terrain edits and tools without a `body` parameter work on the body the player is on.
- Yaw 0 faces -Z (north), yaw 90 faces +X (east). Pitch is positive when looking up. Angles are degrees.
- `time_of_day` is the solar time at Terra's spawn site, in hours: about 6 is sunrise, 12 noon, 18 sunset.
  Other places and bodies have their own day and night. **The clock runs** (real time by default): set
  `time_scale: 0` to hold the sky still, `day_length_minutes: 20` for short days. Setting `time_of_day` moves
  the one simulation clock, so the moon and planets move with it. `get_sky` gives sun, phases and eclipses.
- **Physics is derived, not typed in.** Gravity comes from each body's mass and your distance (`gravity_at`),
  orbits from Kepler's laws, days from the body's spin. See [docs/PHYSICS.md](docs/PHYSICS.md).
- The world is procedural. `query_terrain` gives height, slope, forest density and biome at any point;
  `find_sites` returns flat dry building sites. Use them before building.

## Building things
- **Terrain edits:** `edit_terrain {kind: "flatten", x, z, radius, height?, falloff?}` flattens and clears
  vegetation. `raise` lifts (or with a negative height lowers) the ground. `clear` removes vegetation only, `glade` makes a wild clearing with a ragged edge of bushes and young trees.
  `undo_terrain` removes the most recent edit. Up to 262,144 edits: queries only visit the edits near
  a point, so a town can use one per plot and a string of them along each road.
- **Entities:** `spawn_entity {mesh, position, rotation, scale, color, emissive, snap_to_ground, script, tags, data, name, collider}`.
  `mesh` is `cube`, `sphere`, `cylinder`, `cone`, `plane`, `tree:<species>` (24 species, see `describe_engine`),
  or a path to a `.gltf`/`.glb` file relative to the engine's working directory. With `snap_to_ground: true`,
  `position[1]` is the height above the terrain. Primitives are 1 m across and centred on their origin, so a cube
  resting on the ground has `position[1] = scale[1] / 2`. Add `body`, or `lat`/`lon`/`height`, to place it elsewhere.
- **Matter:** every entity has a mass (material density times volume; `material` is a name from
  `list_materials`, or pass `density` or `mass`). `get_entity` returns `physics` with mass and weight. With
  `dynamic: true` it is a rigid body (rapier): it falls, tumbles, rolls, stacks, knocks other things over, hits
  tree trunks, vehicles (both ways) and static entities, is pushed by the player, is slowed by air, floats or sinks in
  water as its hull lies and drifts with rivers
  (`upright: true` stops it tipping over; hard hits raise `entity_hit`); `velocity` sets its speed and
  `apply_impulse {id, impulse}` pushes it. Static entities (the default) are not simulated.
- **Many at once:** `batch {calls: [{method, params}, ...]}` runs up to 5000 calls in one frame. `scatter` places
  copies of a mesh by rule (slope, height, forest density, spacing). `query_entities`, `update_entities` and
  `delete_entities` work on filters.
- **Editing like an editor (Autbot Studio uses the same tools):** `set_parent {ids, parent}` makes children
  that follow their parent wherever it moves (positions stay world values); `hierarchy {filter?, depth?}` shows
  the tree. `select {ids | filter | add | remove | clear}` sets the selection shared with the Studio UI;
  `get_selection` gives bounds and pivot. `transform_entities {translate?, rotate?, scale?, pivot, space, snap}`
  acts on the selection (or `ids`) like a gizmo; `duplicate_entities {offset}` copies with children.
  `create_prefab {name}` saves the selection to `prefabs/<name>.json`, `spawn_prefab {name, position, rotation?,
  scale?, snap_to_ground?}` places it, `update_prefab {name, from?}` pushes changes to every instance (instance
  overrides kept), `list_prefabs`. Models, `.rhai` files named by `data.script_file` and prefab files reload
  when they change on disk (`hot_reload`, event `hot_reloaded`). `delete_entity {id, children: "delete"}` removes
  a subtree. See [docs/SCENE_EDITING.md](docs/SCENE_EDITING.md).
- **Check your work:** `multi_view` photographs a spot from several sides. `scene_snapshot` then `scene_diff`
  shows exactly what changed.
- **Behaviour:** Rhai scripts. An entity's `script` can define `fn init()` and `fn update(dt)`; the constant `ID`
  is its id. Global scripts are installed with `set_script {name, source}`. Run code once with `run_script`;
  check code without running it with `lint_script`. Script errors appear in `console_log` and `list_scripts`.
- **Settings:** `set_settings {"time_of_day": 18.5, "tree_distance": 3000}` or `{"preset": "ultra"}`.
  `describe_settings` lists every setting with its range. `{"physics": "realistic"}` or `"arcade"` sets the
  physics settings together (`gravity_scale`, `player_gravity_scale`, `air_drag`, `time_scale`, `day_length_minutes`).
- **World streaming:** the surface is cut into cells (~256 m). Entities of cells beyond `stream_radius` (1.5 km)
  are unloaded into the world store (RAM, then disk) and come back as the camera nears; static entities and
  resting dynamic ones without a script stream, `stream: false` keeps one live. Spawning far from the camera
  goes straight to the store (no live limit). `get_entity`/`update_entity`/`delete_entity` work on unloaded
  entities by id; `query_entities {include_unloaded: true}` searches them. `world_stats`, `world_cells`,
  `get_state.world`. See [docs/WORLD_STREAMING.md](docs/WORLD_STREAMING.md).
- **What happens while nobody looks:** an entity's `lifecycle` is a state plus rules over game days
  (`set_lifecycle {id, preset: "storefront"}`; presets in `lifecycle_presets`: storefront, house, vehicle_wreck,
  litter, debris, crop; games add their own in `rules/lifecycle.json`). `damage_entity {id}` puts it in its damaged
  state; it is boarded up, repaired, towed or swept up on the clock, the same whether you watched or came back days
  later (cells catch up as they load, `get_entity` computes it on read). `skip_time {days}` moves the clock on.
  Events `lifecycle_changed`, `cell_caught_up`. Entities with `interior: "<building>"` (plan_building's rooms and
  furniture) are live only within `interior_radius` (80 m) of their building.
- **Persistence:** `save_scene {path}` and `load_scene {path}` write and read plain JSON (settings, universe,
  terrain edits, entities, scripts, player). You can also edit that JSON directly, or pass `load_scene {scene: {...}}`.
- **Save games:** `save_game {slot}`, `load_game {slot}`, `list_saves`, `delete_save`, `set_autosave {minutes}`. Slots live in
  `saves/`; loading keeps the machine's quality settings. Checkpoint with a slot before a risky change and load it to roll
  back. Players use F5/F9 and the Esc menu. See [docs/SAVES.md](docs/SAVES.md).
- **Input actions:** what the player does is a named action bound to keys, mouse and gamepad (`get_bindings`,
  `set_bindings`). `define_action {name: "interact", bindings: ["key:e", "pad:west"]}` adds a game action; scripts read it
  with `action_down("interact")`, agents get `action` events and hold it with `set_input {actions: ["interact"]}`.
  Xbox, PlayStation (DualSense, DualShock 4) and Nintendo pads work natively.
  See [docs/INPUT.md](docs/INPUT.md).
- **Button prompts:** UI text may hold tokens such as `{interact}`, `{jump}` or `{move}`; they are drawn as the key or
  pad button for the device in use (a key cap, a green A, a blue cross) and switch when the player changes device.
  `prompt_text {text}` reads it as the player sees it; scripts use `ui_prompt(id, action, text)` and `action_label(name)`.
- **Sound:** the world sounds itself (wind, rain, thunder, water, wildlife, footsteps, trees, engines, shots, crashes,
  doors, sirens, crowds, menus), all procedural. `play_sound {sound, position | entity}` adds a 3D voice (`gunshot`,
  `explosion`, `impact` with `material`, `glass_break`, `siren`, `cheer`, `ui_click`, `footstep` with `surface` and
  `shoe`... or a `.wav`) with distance, pan, Doppler, the speed of sound and occlusion by terrain and walls.
  `define_acoustic_zone {name, preset, box, portals}` makes rooms with their own reverb and doors (`set_portal`);
  `set_mix {bus, volume, mute, solo, lowpass, duck}` mixes six buses; `play_dialogue {path | sound: "babble", speaker,
  priority, policy}` ducks the rest; `set_music {state, intensity}` (off by default), `music_stinger`;
  `vehicle_sound`; `set_footsteps {shoe}`; `set_anim_sounds` times sounds to clips. `audio_state` gives meters,
  placed voices, reverb, dialogue and music in numbers, so you can check sound without ears; `record_audio {path,
  seconds}` writes a `.wav`. See [docs/AUDIO.md](docs/AUDIO.md).
- **Third person:** `set_settings {view: "third"}` (console `view 3p`, key `Tab`) shows the player's character over the
  shoulder; first person is the default. `set_player_character {model, scale, clips: {idle, walk, run, sprint, jump, fall,
  land, crouch_idle, crouch_walk, swim, aim}}` gives a game its player model (missing clips fall back; default: a generated
  person, `marcus`; `"mannequin"` is a plain figure). `get_state.character` / `character_state` report grounded, speed, stance and action; `set_input` and
  `play_test` take `sprint`, `walk`, `aim`. Tune with the `cam_*` and `char_*` settings. See [docs/CHARACTER.md](docs/CHARACTER.md).
- **Generated people (Character Studio):** `create_character {profile | preset | seed | describe, name?, detail?, out?,
  spawn?: {position, animation?}}` makes a rigged, animated person from measured shapes and photographed skins (all built in): body, face (eyes, teeth, 28 blend
  shapes incl. the cinematics visemes), skin tone, hair, beards and layered clothes, a UE-style skeleton with twist bones,
  and 97 clips fitted to the body (walks, strafes, idles, sitting, swimming, fighting...: docs), as a `.glb` cached in `characters/cache/` by profile hash (same profile, same person).
  `character_presets` (ruth, marcus, lena... and every slider), `edit_character {id | name, changes}`, `character_profile`;
  `set_player_character {model: "character:<name>"}`; `set_population {mesh: "generated"}` for residents.
  See [docs/CHARACTER_STUDIO.md](docs/CHARACTER_STUDIO.md).
- **Things in hands:** `data: {carry: ["umbrella", "backpack"]}` on a generated person: `umbrella`, `shopping_bag`, `briefcase`,
  `basket`, `handbag`, `parcel`, `cup`, `phone` (looked at), `call` (at the ear), `shoulder_bag`, `backpack`; `"umbrella#b02020"`
  sets a colour. The arm holds it whatever clip plays. Residents get theirs by themselves (src/population/things.rs).
- **Cloth and hair:** clothes and long hair of characters are simulated (XPBD on a coarse proxy, collisions with
  capsules fitted to the skeleton, wind, inertia, teleport resets; offsets added in GPU skinning). Character Studio
  marks skirts, coats, hems and long hair itself; any glTF names its parts in `data.cloth {materials, pin}`.
  `cloth_state {id?}`, `set_cloth {id, garment?, enabled?, stiffness?, damping?, wind_scale?, reset?}`; settings `cloth`,
  `cloth_budget`, `cloth_distance`. Hair is alpha-tested cards. See [docs/CLOTH_AND_HAIR.md](docs/CLOTH_AND_HAIR.md).
- **Life in faces:** generated people within 25 m of the camera blink, look at whoever they talk with, at their way and at
  the player, breathe, have a mood, and move mouth, brows and head while they talk (a talking clip, or the entity named by
  `play_dialogue`) or listen (src/charlife/). `set_morph_weights`, IK targets and interactions win. Settings
  `character_life`, `character_life_distance`. See "Life in a face" in [docs/CHARACTER_STUDIO.md](docs/CHARACTER_STUDIO.md).
- **Animation:** glTF models play their clips: `list_animations {id}`, `play_animation {id, clip, speed?, once?}`,
  `animation_state {id}` (or the entity fields `animation`, `animation_speed`, `animation_once`). Changing clip blends;
  `once` raises `animation_finished`. Scripts: `play_anim`, `play_anim_once`, `stop_anim`, `set_anim_speed`, `get_anim`.
  Textured models keep their colours. Skinning runs on the GPU, so crowds of hundreds of characters are cheap
  (`animated_vertex_budget`, default 4.5 million vertices; far and unseen ones are posed less often,
  `anim_lod_distance`). Blend shapes (morph targets, e.g. faces) play with clips or are set by hand with
  `set_morph_weights {id, weights: {"smile": 1}}`. See [docs/ANIMATION.md](docs/ANIMATION.md).
- **Animation graphs:** JSON state machines (conditions on parameters, exit time, cross-fades, any-state, priority,
  nesting), 1D/2D blend spaces with synced feet, layers with bone masks, additive poses, root motion and events at clip
  times. `define_anim_graph {name, graph}`, `set_anim_graph {id, graph}`, `set_anim_param {id, name, value | params}`,
  `anim_graph_state {id}`; entity fields `anim_graph`, `anim_params` (saved with scenes); events `anim_event {id, name}`.
  Scripts: `set_anim_param`, `anim_trigger`, `anim_state`, `anim_events`, `anim_root_motion`. See [docs/ANIMATION_GRAPHS.md](docs/ANIMATION_GRAPHS.md).
- **IK and retargeting:** `foot_ik: true` plants a humanoid's feet on slopes and props (no sliding); `set_ik_target {id, chain:
  "hand_l"|"hand_r"|"foot_l"|"foot_r"|"head"|<bone>, target | entity + offset, weight, blend_time}` reaches or looks,
  `clear_ik_target` lets go, `ik_state` shows what it did. `animation_source: "other.glb"` plays another humanoid's
  clips (retargeted); `retarget_animation {from, to, out?}` writes them into a file; `humanoid_map` shows the bone
  map (override in `data.humanoid_map`). See [docs/IK.md](docs/IK.md).
- **Rag dolls:** `ragdoll {id, mode: "full"|"powered"|"off", strength?, impulse?: {part|point, vector}, bones?, get_up?}`
  on any humanoid glTF entity or the player (`id: "player"`, mannequin too): capsules per bone with human joint limits;
  `powered` follows the animation with a strength and staggers when pushed (a push with no mode is a hit reaction);
  `full` falls limp and gets up by itself (get-up clip face up or down if the model has one); `bones: "upper"` is a
  partial rag doll. `ragdoll_state {id}`. In third person long falls (`ragdoll_fall_height`) and cars faster than
  `ragdoll_vehicle_speed` knock the player down. Events `ragdoll_started`, `ragdoll_settled`, `got_up`, `player_fell`,
  `vehicle_hit_character`. See [docs/RAGDOLL.md](docs/RAGDOLL.md).
- **Contextual interactions:** doors (hand on the handle, the leaf swings on its hinge), chairs and benches, vehicle seats
  (hands on the wheel, feet on the pedals), pickups (one or two hands, carry, drop, throw) and people (look at each
  other) offer points by themselves; `define_interaction {id, points}` adds your own (approach, facing, seat, hand IK
  targets, exit, anim). `interact {target | vehicle, actor?, point?, action?}` makes the player or an NPC walk there and
  use it; `list_interactions {near?}`, `interaction_state`. The player gets an `{interact}` prompt (E / pad west) in
  third person, steps over or vaults low obstacles and fits its feet to stair treads; speakers of `play_dialogue` are
  looked at. Events `interaction_started`, `interaction_finished`. See [docs/INTERACTIONS.md](docs/INTERACTIONS.md).
- **Lights:** `spawn_light {position, preset}` (lamp, torch, candle, street, spot, lantern, neon, campfire) or
  `set_light {id, preset?, color, brightness, range, spot, flicker, on}` on any entity; `brightness: 1` is the noon
  sun at 1 m. Fires and explosions light their surroundings. Up to 4096 per frame (`max_lights`, clustered). Lights with `shadows` (the presets but candle and neon)
  cast shadows: ray traced on GPUs that can, else shadow maps for the nearest few (`local_shadows`, `set_light {shadows, size}`). `list_lights`,
  `light_presets`. Scripts: `light_on`, `set_light`, `set_light_color`. See [docs/LIGHTS.md](docs/LIGHTS.md).
- **Particles:** `spawn_particles {preset, position | entity, style?}` starts smoke, fire, campfire, sparks, dust, steam,
  splash, explosion, blaze (a car or house on fire), magic, fireflies, leaves, snow, waterfall_mist or blood; any field
  changes (`style: {rate, size, color, glow, wind...}`; presets of several emitters scale as one). `update_particles`, `stop_particles`, `list_particles`, `particle_presets`. Scripts: `particles`,
  `particles_on`, `stop_particles`. See [docs/PARTICLES.md](docs/PARTICLES.md).
- **Game UI:** `ui_show {id, kind: "text"|"panel"|"bar"|"dialogue"|"tracker"|"marker"|"counter"|"stars"|"ammo"|"prompt"|"icon"|"banner",
  anchor, offset, size, title, text, items, icon, color, value, max}` puts a game's own interface on screen (`ui_update`,
  `ui_remove`, `ui_list`); `ui_toast {text, seconds}` shows a short message, `ui_notify {title, text, icon}` a notice in the
  feed. A `marker` stands on a `position` in the world and on the minimap (`route: true` draws the way). Scripts use `ui_text`,
  `ui_bar`, `ui_remove`, `ui_toast`, `ui_notify`. `rumble {low, high, seconds}` shakes the pad. Widgets appear in screenshots. See [docs/GAME_UI.md](docs/GAME_UI.md).
- **Cutscenes and voice:** `create_cutscene {shots: [{framing: "over_shoulder", subject, other, line: {speaker, text}}]}`
  builds a cutscene from a shot list; `cutscene_create`, `cutscene_add_track`, `cutscene_add_key` and `cutscene_set`
  edit one (`cinematics/<name>.json`: cameras with lenses, cuts and transitions, actors, dialogue, lights,
  environment, music, sfx, events). `cutscene_play {name}` takes the camera until it ends (Esc skips);
  `cutscene_seek`, `cutscene_pause`, `cutscene_state` (camera, FOV, depth of field, subtitle, visemes),
  `cutscene_preview {name, times}` (screenshots), `cutscene_validate`. Voices: `voice_profile_set {name, profile}`
  (`voices/<name>.json`), `dialogue_line_set`, `direct_performance {line, emotion, intensity, emphasis, takes}`,
  `select_take`, `dialogue_preview` (timings, pitch, levels), `generate_facial_animation`, `export_dialogue_wav`.
  Changing a line re-times it and moves everything after it. Scripts: `play_cutscene(name)`, `cutscene_playing()`.
  See [docs/CINEMATICS.md](docs/CINEMATICS.md).
- **Shipping a game:** `create_game {dir, name}` writes `game.json` and saves the world as the start scene with the files it uses;
  `check_game {dir}` validates it; `package_game {game, out}` makes a folder for players (executable named after the
  game, launchers, README, licence); all three list `missing_files`. `autbot --game <dir>` runs a game folder. See [docs/GAMES.md](docs/GAMES.md).

## Undo, transactions and working beside other agents
- Every tool call that changes the world is journaled. Pass `_agent: "your-name"` on every call (any tool accepts
  it, and `_workspace`) so your changes carry your name. `history {limit?, author?, seq?}` lists changes.
- `undo {steps?}` / `redo {steps?}` take back the last call, a whole `batch` or a whole committed transaction
  (deleted entities return with their ids; terrain edits, scripts, settings and loaded scenes too).
  `undo {author}` undoes only your last step and refuses if someone else changed the same things since.
- `begin_transaction {name}` ... `commit_transaction` makes many calls one undo step; `abort_transaction`
  reverts them all. One open transaction per `_agent`.
- `rollback_changes {author | workspace | transaction | since_seq}` reverts just those changes and keeps
  everyone else's. On conflicts (someone later edited the same entity, terrain edit, script or setting) nothing
  changes and the conflicts are listed: retry with `partial: true` or `force: true`.
- `workspace_create {name, region: {x, z, radius} | {min, max}, claim: true}` claims an area: edits there by other
  authors are refused unless they pass `_workspace: name`. `workspace_list`, `workspace_claim`,
  `workspace_release`, `workspace_merge` (accept the work). Event `changed` reports each journal change.
- Not journaled: camera, input, UI widgets, sounds, particles, vehicles, nav data. Guide: [docs/EDITING.md](docs/EDITING.md).

## Asset library (Asset Manager)
- `asset_roots {add, name?, licence?}` adds a library folder: local, a mapped drive or a `\\server\share` (network
  paths are allowed only inside roots the person configured). `index_assets {}` indexes them in the background
  (incremental; `asset_info {}` shows progress). Nothing here changes the world.
- `search_assets {query}` finds assets by meaning offline (stemming, synonyms such as shop = store, cooler = fridge,
  car = sedan, era and condition words, BM25). Split a shopping list with commas: each clause gets its own `groups`
  entry and shares style words such as "weathered American". Every result has `why`. `like: path` finds similar ones;
  `filters: {max_tris, has_skeleton, licence, max_size...}` narrows. `find_duplicates` lists exact and near copies.
- `import_asset {path, generate: {lods: true, collision: "convex", thumbnail: true}}` copies or converts (OBJ to GLB;
  FBX/USD/.blend through Blender) into `assets/imported/<name>/`, fixes centimetres and Z-up, writes an
  `.asset.json` sidecar, and returns a `mesh` path for `spawn_entity`. Check `units_reason`; pass `scale`, `units`
  or `up_axis` if the guess is wrong.
- Also: `generate_lods`, `generate_collision {kind: box|convex|convex_decomp|trimesh}`, `asset_thumbnail` (an image),
  `asset_info {path}`, `asset_license {path, set?}` (check before shipping), `check_skeleton {a, b}` (Mixamo, UE5/Quaternius,
  Rigify bone mapping for retargeting). See [docs/ASSETS.md](docs/ASSETS.md).

## The visual editor (Autbot Studio)
- A person may be editing in **Autbot Studio** (F1 in the game window; `autbot studio`). Its every edit is an ordinary
  tool call, so your changes and theirs go through the same tools and the editor shows yours live.
- `studio {open?, play?, select?, frame?, gizmo?, space?, snap?, grid?, colliders?, bounds?, top_view?, physics_preview?,
  panels?, camera_speed?}` opens or closes the editor and sets what it shows; `select: [ids]` with `frame: true` points
  the person at something. `studio_state` reports whether it is open (and in a window), the selection, gizmo, snapping,
  overlays and the editor camera. While it is open the camera is the editor's; closing it returns the player.
- `studio {open_scene | save_scene}` opens and saves scene files as the person's File menu does. `studio_ui {click: "Create",
  text?, key?, picture?, widgets?}` uses the panels without a window, to see or test what a person sees.
- Console: `studio [on|off|play|state]`. Guide: [docs/STUDIO.md](docs/STUDIO.md).

## Planets and procedural generation
- `get_body {body}` returns a body's full definition, including its terrain recipe: a base height plus up to 12
  noise layers. `procgen_presets` lists the built-in recipes (`earthlike`, `simulated`, `earth`, `archipelago`, `desert`, `ice`, `moon`).
- `set_terrain {body, preset | terrain | biome | seed | biomes | climate | flora | shape}` changes how a body is generated.
- **A new planet in one call:** `set_terrain {body: "Terra", seed: 42, biomes: {"forest": 3, "tundra": 1, "hot_desert": 1}}`
  (console: `planet new 42 forest:3 tundra:1 desert:1`). `biomes` picks from a library of 27 Earth biomes
  (`list_biomes`), placed by climate; `"all"` uses every one, a single name covers the planet.
  `climate: {showcase_km: 2.5}` shrinks the climate so every biome gets a fair share in flowing regions
  a few km across; the default start scene `scenes/showcase.json` uses it on simulated land (preset `simulated`, seed 3): all
  27 biomes lie within about 7 km of its spawn, with a river, the coast, 1,775 m peaks and seven towns.
  `define_body {name, parent, radius, surface_gravity, orbit, preset, terrain, ...}` adds a planet or moon.
  Pass any two of `radius`, `mass`, `density`, `surface_gravity`, `escape_velocity`; the rest is derived and
  contradictions are refused. Orbit periods follow from the parent's mass (`orbit.semi_major_axis` or
  `orbit.period`); a day from `rotation_period` or `day_length`.
  `remove_body {name}` removes a body. Look at the result with `screenshot {body, lat, lon, alt}`.
- **Plants outside the usual:** `set_terrain {body, flora: "jurassic"}` or `{flora: {tree_scale: 2, tree_density: 0.5,
  undergrowth_scale: 2, grass_height: 0.5, species: {tree_fern: 5, oak: 0}, biomes: {savanna: {tree_density: 0.3}}}}`.
  Every dial is 1 by default. Presets: `earth`, `jurassic`, `carboniferous`, `ice_age`, `miniature`, `overgrown`
  (console: `planet flora jurassic`, `planet new 42 all flora:jurassic`). `get_body` shows `flora_in_effect`. Biomes have regional variants (dense and open woods, dune sea and cactus desert); `flora: {variation: 0}` turns them off. Animals (insects, fish, birds, ducks, herons, deer, elk, caribou, gazelles, zebras, wildebeest, bison, musk-oxen, wild asses, mountain goats, and wolves and big cats that stalk the herds) are decoration placed by rule per biome; `flora: {fauna_scale: 0}` removes them, `census` counts them.
- **How drastic or level the land is:** `set_terrain {body, shape: "gentle"}` or `{shape: {relief: 0.7, ruggedness: 1,
  mountain_height: 1, valley_depth: 1, valley_width: 1, flatness: 2, cliffiness: 0, max_slope: 35,
  biomes: {taiga: {ruggedness: 2}}}}`. Every knob is 1 by default (`max_slope` is degrees, 0 = off). Presets: `default`,
  `gentle`, `flat`, `dramatic`, `plateau`, `playable` (console: `planet shape gentle`, `planet shape relief:0.5
  taiga.ruggedness:2`, `planet new 42 all shape:gentle`). `get_body` shows `shape_in_effect` and `walkability`
  (share of the land under 30 degrees). The slope cap holds for at least 99% of the land and lowers mountains to do it.
- **A planet simulated from its seed (the most realistic land):** `set_terrain {body: "Terra", seed: 42, preset:
  "simulated", biomes: "all"}` (console `planet simulate 42`) moves plates, raises mountains, rains on them and lets
  rivers wear them down to the sea; takes 20 to 40 s once, then it is cached. `geology` in `set_terrain`/`define_body`
  sets the rules (`ocean`, `age`, `rain`, `lakes` ...) and land forms by hand (`features`: a range, rift, sea, lake along
  a path). `planet_report` describes it and draws maps of it; `find_places {kind: "harbour"}` finds where to build
  (river_mouth, confluence, pass, valley, plain ...). Scene `scenes/genesis.json`. See [docs/PLANETS.md](docs/PLANETS.md).
- **The real Earth:** `scenes/earth.json` is the Earth at its real size (6,371 km) with real coasts, mountains, sea
  floor and biomes from data (preset `earth`, layer kinds `earth`, `earth_relief`, `earth_coast`), the Sun and the Moon.
  Console `cities` / `city tokyo` builds one of ten major cities at its real place (it moves the spawn site there
  first: far from the site the frame stretches layouts, so do the same with `define_body {spawn}` before building far
  away). World maps mark the cities. See [docs/EARTH.md](docs/EARTH.md).
- `sample_noise` evaluates one noise function at points, to preview a layer.
- Details and a worked example: [docs/PROCGEN.md](docs/PROCGEN.md), [docs/UNIVERSE.md](docs/UNIVERSE.md).

## Towns, buildings and roads by rule (architect)
- `architect_options` lists every knob: eras (prehistoric to far future), regions, wealth levels, settlement kinds,
  road alignments and building types. `describe_rules` shows the resolved rules for a place, section by section.
- **When:** `year` and `technology` (0 to 10) in any planning tool, or the world's own sliders `world_year` and
  `technology` (`technology {year: 1890, set: true}`); `technology {year}` lists what a period can build.
- **Names:** `make_names {kind: "airline", count, year, region}` makes names up; `lore {kinds, sites, words}` sets your own,
  which win on every sign and are saved with the scene.
- **Shops:** each has a `trade` (`plan_building {building: "shop_house", trade: "bakery"}`) and a name on its sign
  (`get_plan` gives `name` per building). `lore {sites: {"<plan>/<building id>": "The Gilded Eel"}}` renames one on the spot.
- `plan_settlement {describe: "a poor riverside fishing village in medieval Japan", build: true}` plans and builds a
  whole place: site, roads over the land, walls, civic buildings and landmarks sized to the population, homes by wealth,
  wells, lights, bus stops, fields. Knobs (`era`, `region`, `wealth`, `settlement`, `population`, `seed`) win over the
  words; `rules` overrides any rule field. Every plan is validated and anything that breaks a rule is dropped.
- **Skyline:** how high a place builds follows from its people, region, wealth and year; `skyline: "none"|"low"|"medium"|"high"|"supertall"`
  in `plan_settlement` and `plan_city` sets it (or `rules: {skyline: {tallest_floors: 60, designs: {deco: 4, crystal: 0}}}`).
- `plan_building {building, build: true}` plans one interior to the era's codes (doors, stairs with landings and
  railings, washrooms, light, furniture clearances). `plan_road {to: [x, z]}` routes one road over the land.
- **Public buildings** (police_station, fire_station, hospital, clinic, school, library, courthouse, town_hall, post_office,
  museum, prison, water_treatment, sewage_works, power_station, stadium, arena) are planned by department with public, staff
  and secure zones, equipment of their `year` and `technology`, door plates and a directory. `plan_building` returns
  `departments`; `title` sets the name on the signs, `town` the town's (in `plan_settlement` and `plan_city` too), and
  `lore {sites: {"<plan>/<building id>": name}}` names one building of a town.
- `plan_city {build: true}` (or `districts: [{kind, wealth?, population?}]`, `describe`) builds a city of districts
  with their own identities (downtown, residential by wealth, shopping, industrial, waterfront, parks, construction,
  rural, airport) joined by arterials; each district is the plan `<city>/<district>`, `clear_city` removes it all.
  Every building site has `district` and `jobs`. `city_lod` sets the distance tiers: block proxies far away,
  furnished interiors near doors.
- **Street props** are models from `assets/props` where that pack is present (benches, lamps, bins, shop stands, yard and
  building site gear), placed by `rules/architect/props.json`; `spawn_entity {mesh: "prop:<id>", position}` stands one
  up by hand (position = its foot; `architect_options` lists them under `props`). Rooms are furnished from the same pack
  by `rules/architect/props_indoor.json`. See [docs/PROPS.md](docs/PROPS.md).
- Plans are kept by `name`: `validate_plan`, `get_plan`, `clear_settlement`. Built entities are tagged
  `architect` and `settlement:<name>`. Guide: [docs/ARCHITECT.md](docs/ARCHITECT.md).
- **Ports, airports, industrial zones:** `plan_site {kind: "airport" | "port" | "industrial", size?, year?, technology?, near?,
  build: true}` builds one where it belongs (shore, wind, noise, neighbours; `placed.why`), `plan_sites {build: true}` all that
  a town and its time would have; `plan_city` does it by itself (`sites: false` stops it). `site_info {site, section}` gives
  runways, stands, berths, loading places, firms, gates; `clear_site {site}` removes one. For games: `flight_procedure
  {procedure, runway, aircraft, stand}`, `shipping_route {berth, direction}`, `site_jobs`, `site_cargo {site, place, load |
  unload, pos}`, `site_traffic {on, rate, now}` (events `aircraft_landed`, `ship_arrived`...). Airport terminals and piers have
  walkable interiors for their year and size. See [docs/SITES.md](docs/SITES.md).
- **Roads between places:** after planning towns, `plan_highways {build: true}` joins all of them (and ports, works, lone
  points in `places`) by a whole network: main roads, second and winding ways, lanes, gravel tracks, Roman roads or
  motorways with slip roads and bridges, barriers, signs, freight corridors, lanes for traffic. Leave everything out for what
  makes sense, or give `describe`, `kind`, `era`, `region`, `ways`, `lanes`, `surface`, `wear`, `rules`,
  `guardrails`. `get_highways {near: [x, z]}` finds a spot on a road and its heading. Whole planets: `plan_world {map:
  true}`, then `build_world_area`. Guide: [docs/HIGHWAYS.md](docs/HIGHWAYS.md).
- **Railways:** `plan_railways {build: true}` joins the towns by a double track with a station each and runs trains of the
  period by timetable (`places`, `trains`, `speed_kmh`); `get_railways` says where every train is and when it leaves. Events
  `train_arrived`, `train_departed`. `ride_train {action: "board"|"sit"|"stand"|"leave"}` puts the player on a train.
  Guide: [docs/RAILWAYS.md](docs/RAILWAYS.md).
- **Lane-level roads:** after `plan_settlement`, call `road_network_build {settlement: name}` (or pass
  `roads: [{points, class, lanes, oneway}]`) for lanes, junctions with a connector per allowed turn, signals, stop and
  yield signs, roundabouts, crossings, sidewalks, parking and motorway ramps. `road_network_info {junction | road | near}`
  and `road_network_check` inspect it; `move_intersection`, `add_road`, `remove_road`, `create_intersection` edit it
  and rebuild only what they touch. `set_signal` (with `green_wave`), `signal_timing`, `set_turn_rule`, `close_road` /
  `reopen_road`, `set_traffic_density`, `add_parking` / `list_parking`, `route_vehicle {to, emergency?}`. Saved with
  scenes under `roads`. Guide: [docs/ROADS.md](docs/ROADS.md).

## Placement, validation and build checks
- **Put things where they belong:** `place_on_surface {id | mesh + spawn, near: [x,y,z] | on: id | ray: {origin, dir}}`
  rests an object by its placement rule: cups on a table top, chairs on the floor turned to open space, vending
  machines with 1 m free in front, lamps hanging under a ceiling, telephones on a wall, vehicles with all four tyres
  down and the body on the slope. `near` is a point at or a little above the surface wanted. It moves the entity
  (snap_to_ground off) and reports the support, contacts and clearances. Prefer it to hand-computing heights.
- **Rules:** `placement_rules` lists the table (support kinds floor, horizontal_surface, wall, ceiling, terrain,
  pavement, wheels; clearances; tilt and sink limits; keywords). An entity's rule comes from `data.placement`
  (`"telephone"` or `{rule, cord_length, allow_overlap, underwater, ignore}`), a `placement:<rule>` tag, or keywords in
  its name, mesh file and tags. `placement_rules {set: {...}}` adds one. `entity_bounds {ids}` gives world boxes.
- **Check the world:** `validate_world {region?: {x, z, radius}, ids?, checks?}` lists issues (floating, buried,
  in_terrain, intersecting, unsupported, wrong_support, tilted, blocked_clearance, inaccessible_door, no_foundation,
  under_water, bad_transform, light_unattached) with a message and a suggestion; `fix_world {issues | region | ids |
  all, kinds?, dry_run?}` drops, lifts, nudges, turns and adds plinths, and lists what it could not fix. Run it after
  building something. Architect towns are checked too (their plan doors).
- **Builds:** `capture_build {label}` saves views and frame times in `builds/<label>/`; capture the next one with
  `views_from` and run `compare_builds {a, b}` for SSIM, RMSE, heatmaps and slowdowns; `list_builds`.
  See [docs/PLACEMENT.md](docs/PLACEMENT.md) and [docs/BUILDS.md](docs/BUILDS.md).
- **Realism:** `python3 tools/realism/judge.py shoot <autbot> <folder>` takes 59 fixed views to hold against photographs
  after a visual change. See [docs/REALISM.md](docs/REALISM.md).

## Maps and NPCs
- **Maps:** `make_map {kind, style}` draws an area map (`size` metres across, centred on the player or `center`),
  a world map (`projection: globe|flat`), the solar `system`, the `galaxy` or a building's floor plan (`interior`).
  Eleven styles (`map_styles`): modern, dark, satellite, topo, scroll, blueprint, hologram, pixel, minimal, sketch, minimap;
  reskin with `style: {preset: "scroll", route: "#2050a0", paper_texture: "art/paper.png"}`. `routes: [{to}]`
  plans and draws routes; `markers` pins things. `set_minimap` sets the in-game minimap (the player toggles it with M).
- **Pathfinding:** `find_path {to, from?, profile?}` plans across terrain, along roads, through doors and up stairs.
  Targets are `[x, z]`, an entity id, `"player"`, a place name or `{building, room}`. Profiles: walker, runner,
  hiker, elder, child, soldier, deer, wolf, horse, cart, car, truck, boat, swimmer, climber, drone.
- **Roads, buildings, places:** `nav_add {roads, buildings, places, obstacles}` tells navigation about them (a
  settlement generator should call this); `nav_info` lists them.
- **NPCs:** `spawn_npc {count, profile, wander | goto | patrol | schedule | follow}` or `npc_behave {id | tag, ...}`
  on any entity; `npc_state` shows progress; events `npc_arrived`, `npc_failed`. Scripts: `npc_goto`,
  `npc_goto_place`, `npc_wander`, `npc_follow`, `npc_patrol`, `npc_stop`, `npc_state`, `find_path`.
- NPCs step aside early for each other, for the player and for vehicles (predictive avoidance).
- Details: [docs/MAPS.md](docs/MAPS.md), [docs/NAVIGATION.md](docs/NAVIGATION.md).

## Population (residents of towns and cities)
- **Built towns and cities come alive by themselves**: residents, lanes and lights, traffic, a second or two after the last
  building stands or a scene with it is loaded. Setting `city_life: false` turns that off; what you make or stop by hand
  (the tools below, `road_network_build`, `traffic_start`, `traffic_stop`, `clear_population`) is left as you put it.
  `population_info.city_life` says what it is doing.
- `populate_district {plan}` gives a stored plan or city its people: names, ages, homes, jobs with hours, family,
  friends, coworkers, personalities, likes, money, needs, moods, memories, opinion of the player. They live their
  days by themselves (utility choice over needs, hours, money and what is open) and are saved with scenes.
- Outside they keep to pavements and crossings, wait at lights, walk with family, and are seen talking, sitting on
  benches, queueing, phoning, working or playing (`doing` in `query_residents`). Bodies are Character Studio people made
  in the background (default mesh `generated`).
- Four tiers by distance: full (entity, steering, perception, 140 m), near (simpler steering, 450 m), district (schedules only), remote (bulk updates beyond 4 km). `set_population` tunes them and the mesh.
- `population_info`, `query_residents {occupation, district, activity, mood, near}`, `get_resident {id | name | entity}`.
- `population_stimulus {kind: "gunshot", by: "player"}` (or a script's `emit("gunshot", "x,z")`; crashes are noticed
  by themselves): people who see or hear it feel, remember, flee, watch, help or enjoy, and report serious things.
  `reputation` is what they think of the player, per district; friends gossip.
- City events: `city_events`, `trigger_event {kind}` (argument, performance, match, celebration, fireworks, closure,
  construction, accident, fire); emergencies bring on-duty police, paramedics and firefighters. Events
  `crowd_reaction`, `witness_report`, `emergency_response`, `city_event_started`, `city_event_ended`.
- Details: [docs/POPULATION.md](docs/POPULATION.md).

## Destruction (trees, objects, buildings, explosions)
- What can break depends on the game: `set_destruction {profile}` with `static`, `light` (the default),
  `survival`, `sandbox`, `warfare` or `arcade`, plus any field (`effort`, `regrow_days`, `causes`...).
  `describe_destruction` lists them, the wood model and the materials.
- `damage {x, z, energy, cause}` puts joules into the nearest tree's cut (obeys the profile); `fell_tree {x, z,
  direction}` drops one now; `clear_area {x, z, radius, leave: stumps|logs|nothing}` logs in bulk; `query_damage`,
  `restore {all}`. The player chops with the left mouse button (tool `swing`). Felled trees leave stumps and logs
  that stay after you leave the area and are saved with scenes. Events `tree_felled`, `tree_landed`, `tree_limbed`.
- **Objects and buildings break too** (src/breakables): `hit_entity {id, energy, point, impulse}` puts joules into a
  crate, window, fence, lamp post or building; `explode {position, energy_kg_tnt}` sets off a blast (Hopkinson-Cranz,
  shielded by walls and hills); `breakable_info {id}` says what a thing takes. Materials decide how it breaks, a
  building opens into wall bays, floors and roof on the first breach and comes down when its support goes; override
  with `data.breakable`. In code everything goes through `breakables::hit_entity`. Events `entity_broken`,
  `building_damaged`, `collapse_started`; `restore` puts things back.
- Details: [docs/DESTRUCTION.md](docs/DESTRUCTION.md).

## Vehicles (BeamNG mods, soft-body physics)
- BeamNG vehicle mods load as they are: put the `.zip` in `mods/` (BeamNG's own mods folder and installation are found
  too, or `vehicle_mount {path}`). `vehicle_list` shows models and configurations; `vehicle_spawn {model?, config?,
  position?, yaw?, paint?}` builds one from its jbeam parts, `.pc` configuration, Collada meshes and materials.
- Vehicles are soft bodies like BeamNG's (nodes and beams at 2000 Hz): panels dent, parts snap off, tyres burst.
  `set_vehicle_physics {profile}` picks `softbody` (default), `durable` (no damage), `arcade` or `off`, plus any field
  (`damage_scale`, `grip`, `abs`, `tcs`, `esc`, `brake_fade`, `engine_damage`, `fuel_use`, `auto_gearbox`...). The
  profile is saved with scenes. Turbo lag, heat, stalling and crash damage to radiator, turbo and shafts are
  simulated; `vehicle_state.powertrain` reports them, `vehicle_control {ignition, nitrous, range}` works them.
- Drive as an agent with `vehicle_control {id, throttle, brake, steer, handbrake, gear}` and `step`; read
  `vehicle_state` (speed, gear, wheels, damage). `vehicle_drive` seats the player (V gets in and out, R repairs);
  `vehicle_reset`, `vehicle_remove`, `vehicle_info`. Events `vehicle_damage`, `vehicle_part_broken`.
- Tyres grip by what they stand on (asphalt, gravel, grass, mud, sand, snow, ice) and how wet it is;
  `vehicle_state.wheels[].surface` names it.
- Cars also push, and are stopped by, dynamic and static entities, falling trees and logs; in deep water they float
  for half a minute, flood, stall and sink (`vehicle_state.water`).
- **Cars crash into each other** (node against triangle every solver step, both cars dent, event `vehicle_collision`).
- **Simulation levels:** every car is `full` (soft body), `rigid`, `light` (kinematic on a path) or `abstract` (route
  and timing only), chosen by distance and budget with seamless switches that keep dents. `vehicle_levels` shows and
  sets the policy; `set_vehicle_level {id, level|auto, pin?}`; `vehicle_path {id, points, target_speed}` gives a car a
  route. `vehicle_spawn {model: "procedural", config: "sedan"|"hatch"|"estate"|"suv"|"pickup"|"van"|"bus"|"classic"|"vintage"|
  "delivery"|"omnibus"}` needs no mod and dents like one (the last four are of the 1930s to 60s; streets have cars of their year)
  (in traffic only cars in a crash are soft bodies, at most `crash_budget`). Event `vehicle_level`.
- **Editing and tuning:** `vehicle_tuning {id}` (effective, imported and derived values; read it first), `vehicle_tune
  {id, ...}` (a sparse overlay applied live; `null` clears a field; check `needs_rebuild`), `save_tuning` /
  `list_tunings` / `delete_tuning`, `tuning_options`, `vehicle_lights` (headlights, indicators, hazards...),
  `vehicle_seats` (seat, door and pedal points in car and world frames, for placing characters). Guide:
  [docs/VEHICLE_EDITOR.md](docs/VEHICLE_EDITOR.md).
- **Traffic:** after `road_network_build`, `traffic_start {center?, radius?, density?, max_cars?, seed?}` fills the
  roads with drivers (IDM following, MOBIL lane changes, signals, signs, give way, pedestrians, parking, crashes).
  `traffic_state` (counts per level, speeds, congestion, violations, ms per frame), `traffic_car {id?}` (one driver's
  decision and why), `set_traffic`, `dispatch_emergency {to}`, `traffic_incident {at}`, `traffic_stop`. Events
  `traffic_violation`. Settings save with scenes, the cars do not. Guide: [docs/TRAFFIC.md](docs/TRAFFIC.md).
- Details: [docs/VEHICLES.md](docs/VEHICLES.md).

## Missions and gameplay (no Rust needed)
- **Missions are JSON graphs**: `create_mission {mission, save: true}` with nodes `objective` (goals: reach, reach_actor,
  event, kill, item, interact, when, survive), `dialogue` (lines, choices), `branch`, `action`, `wait`, `checkpoint`,
  `cinematic`, `random`, `fail`, `end`, plus `requires`, `start_when`, `fail_if`, `time_limit`. Files in `missions/`
  reload by themselves when they change. Guide: [docs/MISSIONS.md](docs/MISSIONS.md).
- **Check before you play:** `validate_mission {mission}` finds broken links, dead ends and impossible goals;
  `simulate_player {mission}` plays every branch headless and reports endings, coverage and stuck paths
  (`campaign: true` for every mission in order, `live: true` to watch the engine play it).
- **Play:** `start_mission`, `mission_state`, `mission_choose {index}`, `mission_skip`, `retry_mission`, `list_missions`.
  The visual editor is at http://127.0.0.1:7777/missions/editor. `gameplay_ids` lists the item, actor and
  mission names to use; the condition `{"dead": "tag"}` is met when every actor with the tag is dead. The player retries a
  failed mission with Backspace or d-pad up.
- **Systems as data:** `gameplay_define {defs, file?}` loads items, shops, properties, progression, factions, crimes,
  law, stealth, weapons, interactions, phone contacts and side activities; `gameplay_state` shows it all; every
  system operation is a tool (`shop_buy`, `wanted_set`, `combat_fire`, `interact_use`, `phone_reply`,
  `activity_start`...). Missions use them through actions (`{"do": "give_item", ...}`) and conditions
  (`{"money": 500}`). Actors are tagged entities (`police`, `civilian`, `guard`, `enemy`...). See
  [docs/GAMEPLAY.md](docs/GAMEPLAY.md); a whole example game is `examples/crime-city/`.

## Play-testing
- `play_test {start, steps: [{seconds, forward, run, jump, ...}], checks}` runs a scripted test with fixed time
  steps and reports pass or fail per check. `assert_state {checks}` checks conditions on their own.
- By hand: `set_camera {x, z, mode: "walk"}`, `set_input {forward: 1, run: true}`, `step {seconds: 3}`
  (deterministic, immediate) or `wait {seconds: 3}` (real time), then `get_state` or `screenshot`, then
  `set_input {}` to release. `set_input` stays in force until you change it.
- `command {line}` runs any console command: `fly`, `orbit`, `goto Selene`, `tp ll 45 10 1000`, `time 6.5`.
- `poll_events` reports what happened (entities spawned, the player landed or entered water, script events
  raised with `emit`), and can wait for the next event.
- **Water is not a floor.** The player wades, then swims (floats at the surface), dives with `crouch: true`
  (or by swimming forward while looking down) and comes up with `jump: true`. `get_state` has
  `player.in_water`, `swimming`, `head_under_water`, `depth`, and `camera.underwater`; events `entered_water`,
  `left_water`, `submerged`, `surfaced`.

## Scripting API (Rhai)
    get_pos(id) set_pos(id,x,y,z) move_by(id,dx,dy,dz) get_rot(id) set_rot(id,yaw,pitch,roll)
    get_scale(id) set_scale(id,x,y,z) set_color(id,r,g,b) set_emissive(id,strength)
    spawn(mesh,x,y,z) despawn(id) exists(id) find(name) tagged(tag) has_tag(id,tag) add_tag(id,tag)
    get_data(id,key) set_data(id,key,value) player_pos() distance_to_player(id)
    terrain_height(x,z) slope_deg(x,z) forest_density(x,z) biome(x,z) is_water(x,z)
    noise(x,z,wavelength,octaves,seed) scatter(mesh,count,x,z,radius,seed)
    time() rand() log(text) print(value) cmd(console_command) emit(name,data)
    get_mass(id) get_weight(id) get_velocity(id) set_velocity(id,x,y,z) apply_impulse(id,x,y,z)
    set_dynamic(id,bool) set_material(id,name) gravity_at(y) air_density(y)
    time_of_day() day() sun_elevation() player_in_water() player_underwater() action_down(name) action_value(name) action_label(name) input_device()
    play_sound(name) play_sound_at(name,x,y,z) ui_text(id,text) ui_bar(id,label,value,max) ui_remove(id) ui_toast(text,seconds) ui_prompt(id,action,text)
    ui_notify(title,text,icon) rumble(strength,seconds)
    particles(preset,x,y,z) particles_on(preset,id) stop_particles(emitter) light_on(id,bool) set_light(id,brightness,range) set_light_color(id,r,g,b)
    play_anim(id,clip) play_anim_once(id,clip) stop_anim(id) set_anim_speed(id,speed) get_anim(id)
    set_anim_param(id,name,value) anim_trigger(id,name) get_anim_param(id,name) anim_state(id) anim_events(id) anim_root_motion(id)
    ragdoll(id,mode) interact(actor,target)
    damage_tree(x,z,joules) fell_tree(x,z,yaw) clear_trees(x,z,radius) destruction_profile()
    hit_entity(id,joules) explode(x,y,z,kg)
    game(op,#{...}) game_var(name) set_game_var(name,value) game_flag(name) money() add_money(n) wanted_level()
    item_count(item) give_item(item,n) take_item(item,n) report_crime(crime) mission_start(id) mission_state(id)
    mission_choose(index) player_level() player_health()

Example: a lantern that bobs and spins.

    fn update(dt) {
        let p = get_pos(ID);
        set_pos(ID, p[0], terrain_height(p[0], p[2]) + 2.0 + sin(time() * 2.0) * 0.3, p[2]);
        let r = get_rot(ID);
        set_rot(ID, r[0] + dt * 45.0, 0.0, 0.0);
    }

Details and more examples: [docs/SCRIPTING.md](docs/SCRIPTING.md).

## Things that will trip you up
- **Coordinates in the setter functions of scripts must be floats:** `set_pos(ID, 3.0, 0.0, 4.0)`, not
  `set_pos(ID, 3, 0, 4)`, which fails with "Function not found". Ids are integers. `lint_script` does not catch this; the error appears in `list_scripts` and `console_log` when the script runs.
- **Loading a scene with `settings` replaces all current settings**, including quality. Send `set_settings` after
  `load_scene`, or leave `settings` out of the scene. (At start-up it is different: `--preset`, `--set` and the
  player's saved quality win over the scene.)
- **A scene without a `universe` key is treated as an old flat-world scene:** the star system is reset to the
  default and heights are re-based onto Terra. Put `"universe": {}` in hand-written scenes to use the default
  system with coordinates taken as written.
- **A scene's `build` list** (`[{method, params}]`, e.g. `plan_settlement`) runs when it loads; see docs/SCENES.md.
- **`load_scene` with a `universe` replaces the whole world** (settings aside): towns, roads, residents, cars and all else
  the scene does not list are gone. Without `universe` only the sections it has change, so `{"scripts": [...]}` adds
  to the world there is. `{"universe": {}}` clears everything.
- **`set_settings {"preset": "extreme"}` is refused** although the preset exists. Use `command {line: "preset extreme"}`.
- **Large tree distances away from Terra can stop the engine.** Use the `high` preset or lower before `goto`
  another body, and do not raise `tree_distance` while on Selene or Rust.
- **`emit(name, data)` loses object maps:** pass a string or a number as data.
- **Every `cmd()` and `command` prints its result to the console.** Do not call `cmd()` every frame.
- **`admin off` only limits console commands** (`fly`, `noclip`, `tp`, `orbit`, terrain edits and similar). Tools such
  as `set_camera` and `edit_terrain` are not restricted.
- **Settings you change are not saved** to the player's settings file; they last until the engine stops, or
  travel with a scene you save.

- **Time runs.** Two screenshots taken minutes apart differ slightly in light. For repeatable pictures set
  `time_scale: 0` first (`autbot shot` does this itself). `step` and `play_test` advance the clock too.
- **Low orbits decay.** Below 60 km on a body with air, drag slows you down. `orbit` without a number is safe.

## Tips
- Screenshots at 1280x720 are a good balance. Use `hud: true` to see FPS and statistics.
- Trees stream in around the camera. `census` only counts tiles that are currently loaded.
- A world holds up to 262,144 entities. The renderer draws those big enough on screen (`entity_min_pixels`, 1.5 px;
  small far props dissolve out), the largest first within `entity_budget` (131,072 a frame), one instanced draw per
  mesh; `get_state` `render.entities` says what was kept and drawn. Far away, world streaming keeps entities in the
  store, so only the cells near the camera count. Vegetation is the instanced path that scales to millions.
- After moving the camera a long way, the view needs a moment to stream in. `screenshot` waits for you;
  `get_state` shows `streaming.pending_tiles`.
- Paths: scenes must end in `.json`, images in `.png` or `.jpg`; network paths are refused. Folders are created.
