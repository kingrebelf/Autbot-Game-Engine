# Game Prop & Mechanical Asset Catalog

A master build list for an asset production agent. Goal: a library big enough that any game can be
assembled by pulling from it. **Characters and creatures are excluded.** Everything here is a prop,
a modular kit piece, a vehicle (without driver), or an animated mechanical object.

---

## 0. How the agent should use this file

### 0.1 Two axes: WHAT × STYLE
Most props exist in many settings (a door, a crate, a lamp). So the catalog is split into:

- **Part A – Style axis (Section 1):** settings / eras / art styles. Each one is a *style tag*.
- **Part B – Archetype axis (Sections 3–9):** universal objects that every game needs.
  Build each archetype once per style tag that needs it.
- **Part C – Setting-unique props (Section 10):** things that only make sense in one setting.
- **Part D – Genre packs (Section 11):** genre-specific gameplay props, any style.

A finished asset = `archetype + style tag` (e.g. `door_single__medieval`, `door_single__scifi_hard`).

### 0.2 Asset ID convention
```
<category>_<object>[_<variant>]__<style>[_<state>]
examples:
  cont_crate_wood_small__medieval
  door_blast_double__scifi_hard
  mech_lever_floor__steampunk
  veh_car_sedan__modern_80s
  door_single__postapoc_damaged
```

### 0.3 Priority tiers
- **P1** – needed by almost every game in that style. Build first.
- **P2** – common; needed by most games of a matching genre.
- **P3** – flavor / niche / hero props.
Untagged items default to P2.

### 0.4 States every prop should consider
`clean`, `worn`, `damaged`, `destroyed` (debris/broken pieces), `open/closed`, `on/off`, `lit/unlit`.
Destructibles should ship with a fractured version or a debris set.

### 0.5 Animated mechanical prop deliverables
For anything marked **[ANIM]**, deliver:
- Separate named nodes for every moving part, with pivots at the true hinge/axle.
- Named animation clips (see Section 4 for standard clip names: `open`, `close`, `idle_loop`, `activate`, `deactivate`, `fire`, `break`, etc.).
- A manifest listing parts, clips, loop/one-shot, and sockets (attach points for VFX, sound, interaction).

### 0.6 Per-asset technical checklist
- Real-world scale (1 unit = 1 m), pivot at base-center (or hinge for moving parts), +Y or +Z up per engine convention
- LOD0/LOD1/LOD2 (+ optional impostor for large props)
- Simple collision mesh
- PBR textures (or flat/stylized palette for stylized tags), shared trim sheets per style where possible
- Sockets/empties: `fx_*`, `snd_*`, `interact`, `attach_*`
- Thumbnail render for the library browser

### 0.7 Suggested build order
1. Section 3 universal archetypes in **3 anchor styles**: `medieval`, `modern`, `scifi_hard` (covers the most games).
2. Section 4 animated mechanisms (generic versions first).
3. Section 5 modular environment kits for the same 3 anchor styles.
4. Section 11 genre packs for the most-wanted genres.
5. Expand to the rest of the style tags in Section 1, highest-demand first (marked ★).
6. Setting-unique props (Section 10) and P3 items last.

---

## 1. Style axis – settings, eras and art styles

★ = high-demand style; build early.

### 1.1 Historical
- [ ] `prehistoric` – Stone Age, caves, bone/hide/wood/stone tools
- [ ] `ancient_egypt` – sandstone, gold, papyrus, obelisks
- [ ] `ancient_mesopotamia` – mudbrick, ziggurats, clay tablets
- [ ] `ancient_greco_roman` ★ – marble, bronze, columns, legion gear
- [ ] `ancient_east_asia` – Han/Qin-era China, bronze, lacquer, early paper
- [ ] `mesoamerican` – Aztec/Maya stone temples, obsidian, jade
- [ ] `viking_norse` – longhouses, carved wood, iron, runestones
- [ ] `medieval` ★ – European 10th–15th c., castles, villages, timber framing
- [ ] `feudal_japan` – Edo/Sengoku, shoji, torii, lanterns
- [ ] `islamic_golden_age` – arabesque tiles, brass, bazaars, astrolabes
- [ ] `renaissance` – Italian city-states, early science, printing press
- [ ] `age_of_sail_pirate` ★ – 1600–1800, galleons, ports, taverns
- [ ] `colonial_frontier` – 1700s settlement, muskets, log cabins
- [ ] `wild_west` ★ – 1860–1900 frontier towns, railroads, saloons
- [ ] `victorian_industrial` – 1840–1900, gaslight, factories, brick
- [ ] `edwardian_1910s` – early cars, airships, ocean liners
- [ ] `ww1` – trenches, biplanes, early tanks
- [ ] `roaring_20s_noir` – art deco, speakeasies, Tommy guns
- [ ] `ww2` ★ – 1939–45, all theaters
- [ ] `atomic_50s` – 1950s Americana, diners, chrome, tube electronics
- [ ] `cold_war_60s70s` – bunkers, spy gear, space race
- [ ] `retro_80s` – arcades, CRTs, synth, neon malls
- [ ] `nineties_y2k` – beige PCs, flip phones, early internet
- [ ] `modern` ★ – 2010s–2020s present day (urban, suburban, rural, industrial, military)

### 1.2 Speculative / genre settings
- [ ] `near_future` – 2040s, clean tech, drones, EVs
- [ ] `cyberpunk` ★ – neon, megacorps, cybernetics, grime
- [ ] `scifi_hard` ★ – realistic space stations, NASA-punk, industrial space
- [ ] `scifi_opera` – sleek, glowing, alien-influenced, laser weapons
- [ ] `scifi_alien` – organic/biomechanical alien tech (non-character)
- [ ] `post_apocalyptic` ★ – scrap, rust, makeshift fixes, nuclear wasteland
- [ ] `zombie_outbreak` – modern + barricades, quarantine, military cordon
- [ ] `steampunk` ★ – brass, gears, pressure gauges, airships
- [ ] `dieselpunk` – heavy riveted steel, diesel engines, alt-1930s/40s
- [ ] `atompunk` – retro-future 50s, ray guns, rocket fins
- [ ] `solarpunk` – green tech, solar, living architecture
- [ ] `biopunk` – grown tech, vats, organic machinery

### 1.3 Fantasy & horror
- [ ] `high_fantasy` ★ – elves/dwarves aesthetic, enchanted items, castles
- [ ] `dark_fantasy` – grim, gothic, bloodstained, cursed
- [ ] `dwarven_forge` – stone halls, rune machinery, mine carts
- [ ] `elven_nature` – living wood, crystal, flowing shapes
- [ ] `magitech` – magic-powered machines, crystal cores, arcane circuitry
- [ ] `gothic_horror` – Victorian manors, crypts, candles
- [ ] `cosmic_horror` – eldritch artifacts, cult paraphernalia, 1920s
- [ ] `modern_horror` – abandoned hospitals, asylums, motels
- [ ] `fairy_tale` – storybook cottages, oversized mushrooms
- [ ] `underwater_atlantis` – sunken ruins, bioluminescence, diving tech
- [ ] `mythic_asian` – wuxia/xianxia temples, jade, spirit relics
- [ ] `desert_arabian_nights` – lamps, flying carpets, palaces

### 1.4 Art-style tags (apply on top of a setting)
- [ ] `real` – photoreal PBR (default)
- [ ] `stylized` – hand-painted / exaggerated proportions
- [ ] `lowpoly` – flat-shaded, palette textures ★ (cheap, very reusable)
- [ ] `toon` – cel-shaded with outlines
- [ ] `voxel`
- [ ] `toy` – plastic/clay/toy-box look (kids, party games)
- [ ] `pixel_hd2d` – 3D props built for pixel-art/HD-2D presentation

---

## 2. Genre → what to pull (lookup table)

| Genre | Core sections to pull | Usual styles |
|---|---|---|
| FPS / tactical shooter | 3, 4, 5, 6 (military), 8 (weapons), 11.1 | modern, ww2, scifi, cyberpunk |
| Battle royale / extraction | 3, 5, 7, 8, 9, 11.1, 11.2 | modern, near_future |
| Third-person action / adventure | 3, 4, 5, 8, 9, 11.4 | any |
| Open-world RPG | 3, 5, 7, 8, 9, 10, 11.3 | medieval, high_fantasy, post_apoc |
| Dungeon crawler / roguelike | 3, 4 (traps), 5.dungeon, 9, 11.3 | medieval, dark_fantasy |
| Survival / crafting | 3, 6 (tools), 9, 11.2, 12 | modern, post_apoc, prehistoric |
| Horror / survival horror | 3, 4, 5, 11.5 | modern_horror, gothic, scifi |
| Stealth / heist | 3, 4 (security), 5, 11.6 | modern, roaring_20s, cyberpunk |
| Racing / vehicular combat | 7, 11.7, 5.road | modern, retro_80s, near_future |
| Flight / space sim | 7 (air/space), 11.8 | ww2, modern, scifi |
| Platformer / puzzle-platformer | 4, 11.9, 9 | stylized, toy, lowpoly |
| Puzzle / escape room | 4, 11.10 | any |
| Tower defense | 4.turrets, 11.11 | fantasy, scifi, steampunk |
| RTS / city builder / colony sim | 5 (buildings), 6, 11.12 | any |
| Farming / life sim / cozy | 3, 6, 11.13 | stylized, modern, fantasy |
| Management / tycoon | 3, 6, 11.14 | modern, retro |
| Sports | 11.15 | modern |
| Party / casual / arcade | 9, 11.9, 11.16 | toy, lowpoly, toon |
| Fighting / arena | 5.arena, 11.17 | any |
| Rhythm / music | 11.18 | neon, toon |
| Card / board / tabletop | 11.19 | any |
| Naval / pirate | 7.water, 10 (age_of_sail) | age_of_sail, ww2 |
| Mech / robot combat | 4, 7 (mech parts), 11.20 | scifi, dieselpunk |
| Walking sim / narrative | 3 (dense clutter), 5 | any |
| Factory / automation | 4, 6, 11.21 | scifi_hard, steampunk, modern |

---

## 3. Universal archetypes (build per style tag)

### 3.1 Containers & storage
- [ ] P1 crate – small / medium / large
- [ ] P1 crate – breakable variant + debris
- [ ] P1 barrel – standing / lying
- [ ] P1 barrel – explosive variant (with hazard marking per style)
- [ ] P1 chest / loot box – closed / open **[ANIM]** lid
- [ ] P1 sack / bag – full / empty / stacked
- [ ] P2 basket / bucket / pail
- [ ] P2 jar / pot / urn – breakable
- [ ] P2 cabinet / wardrobe **[ANIM]** doors
- [ ] P2 drawer unit **[ANIM]** drawers
- [ ] P2 shelf / rack – empty / stocked
- [ ] P2 locker – single / bank **[ANIM]**
- [ ] P2 safe / strongbox **[ANIM]** door + dial
- [ ] P2 shipping container / cargo pod (era-appropriate equivalent)
- [ ] P2 pallet / skid with stacked goods
- [ ] P3 coffin / sarcophagus **[ANIM]** lid
- [ ] P3 trunk / luggage / suitcase **[ANIM]**

### 3.2 Doors, gates, entries
- [ ] P1 door – single **[ANIM]** open/close (push & pull)
- [ ] P1 door – double **[ANIM]**
- [ ] P1 door – locked variant (visual lock, keypad, padlock per style)
- [ ] P1 door frame / doorway (no door) – modular
- [ ] P2 sliding door **[ANIM]**
- [ ] P2 garage / roll-up / portcullis **[ANIM]** vertical
- [ ] P2 gate – fence gate / iron gate **[ANIM]**
- [ ] P2 trapdoor / hatch **[ANIM]**
- [ ] P2 window – openable **[ANIM]**, breakable
- [ ] P2 shutters **[ANIM]**
- [ ] P3 secret door (bookshelf, wall panel, fireplace) **[ANIM]**
- [ ] P3 vault / blast door **[ANIM]** multi-stage

### 3.3 Furniture
- [ ] P1 table – small / dining / long
- [ ] P1 chair / stool / bench
- [ ] P1 bed – single / double / bunk
- [ ] P2 desk (with drawer) / workbench
- [ ] P2 sofa / couch / armchair
- [ ] P2 throne / seat of power
- [ ] P2 counter / bar
- [ ] P2 bookshelf – empty / full
- [ ] P2 rug / carpet / mat
- [ ] P2 curtain / drape / banner
- [ ] P3 mirror – breakable
- [ ] P3 hammock / cot / bedroll

### 3.4 Lighting (all with lit/unlit states + light socket)
- [ ] P1 wall light (torch / sconce / bulkhead / LED strip per style)
- [ ] P1 ceiling light (chandelier / pendant / panel)
- [ ] P1 floor/standing lamp
- [ ] P1 portable light (lantern / flashlight / glowstick)
- [ ] P2 street lamp / light post
- [ ] P2 candle – single / cluster / candelabra
- [ ] P2 campfire / brazier / fire barrel
- [ ] P2 floodlight / spotlight **[ANIM]** pan/tilt
- [ ] P3 searchlight tower **[ANIM]**
- [ ] P3 flickering / broken light variant (emissive animation)

### 3.5 Barriers & cover
- [ ] P1 wall cover – low / high (chest-high for shooters)
- [ ] P1 fence – section / post / corner / broken
- [ ] P1 sandbags – straight / curved
- [ ] P2 barricade (wooden boards / concrete jersey barrier / energy shield)
- [ ] P2 railing / balustrade
- [ ] P2 traffic cone / bollard / stanchion
- [ ] P2 barbed wire / razor wire
- [ ] P2 tank trap / hedgehog / spike barrier
- [ ] P3 deployable cover **[ANIM]** unfold

### 3.6 Signage & information
- [ ] P1 sign – wall / hanging **[ANIM]** swing / post
- [ ] P2 notice board / poster wall
- [ ] P2 map table / wall map
- [ ] P2 direction signpost
- [ ] P2 screen / monitor / display (era equivalent: chalkboard → CRT → hologram)
- [ ] P3 billboard / neon sign (emissive flicker)

### 3.7 Clutter & small props (dense dressing)
- [ ] P1 book – closed / open / stack
- [ ] P1 paper / scroll / document / letter
- [ ] P1 plate / bowl / cup / mug / bottle
- [ ] P1 food items – bread, fruit, meat, canned/ration (per style)
- [ ] P2 tools scatter (hammer, wrench, saw – see Section 6)
- [ ] P2 cutlery, cookware, pots, pans
- [ ] P2 clothing pile / hanging clothes (cloth sim-ready)
- [ ] P2 trash / debris / rubble piles
- [ ] P2 rope coil / chain coil / cable coil
- [ ] P2 bones / skull (non-character dressing)
- [ ] P2 coins / gems / treasure pile
- [ ] P3 musical instruments (lute, drum, piano, guitar, synth)
- [ ] P3 toys / games / dice / cards
- [ ] P3 clocks (wall / pocket / grandfather **[ANIM]** pendulum)

### 3.8 Utilities & infrastructure
- [ ] P1 pipe – straight / bend / tee / valve (modular)
- [ ] P1 cable / wire run, conduit
- [ ] P2 vent / grate / duct **[ANIM]** fan
- [ ] P2 water source – well / pump / tap / fountain **[ANIM]**
- [ ] P2 generator / power source **[ANIM]** idle vibration
- [ ] P2 fuse box / breaker panel **[ANIM]** switches
- [ ] P2 water tank / fuel tank / silo
- [ ] P3 antenna / radio mast / dish **[ANIM]** rotate

### 3.9 Hazards
- [ ] P1 spikes (floor) **[ANIM]** pop-up
- [ ] P1 fire / burning debris host
- [ ] P2 electric hazard (exposed wire, tesla coil, arc) – VFX socket
- [ ] P2 toxic / acid puddle host, leaking barrel
- [ ] P2 steam vent **[ANIM]** burst
- [ ] P2 collapsing floor section (pre-fractured)
- [ ] P3 laser grid (sci-fi) / tripwire (modern) / pressure plate (ancient)

---

## 4. Animated mechanical props (the agent's strength)

Standard clip names: `idle_loop`, `activate`, `deactivate`, `open`, `close`, `fire`, `reload`,
`spin_up`, `spin_loop`, `spin_down`, `extend`, `retract`, `break`, `destroyed_idle`.

### 4.1 Inputs / interactables
- [ ] P1 lever – wall / floor / 2-state / 3-state **[ANIM]**
- [ ] P1 button – wall / floor / big red / pressure plate **[ANIM]**
- [ ] P1 switch panel / toggle bank **[ANIM]**
- [ ] P2 valve wheel **[ANIM]** rotate
- [ ] P2 crank / winch handle **[ANIM]**
- [ ] P2 keypad / card reader / scanner (emissive states)
- [ ] P2 dial / combination lock **[ANIM]**
- [ ] P2 rotary/slider console **[ANIM]**
- [ ] P3 pull-chain / bell rope **[ANIM]**
- [ ] P3 key-in-lock / keyhole insert **[ANIM]**

### 4.2 Transport & movement mechanisms
- [ ] P1 elevator / lift platform **[ANIM]** with doors
- [ ] P1 moving platform – linear / rotating / pendulum **[ANIM]**
- [ ] P2 drawbridge **[ANIM]**
- [ ] P2 conveyor belt – straight / curve / ramp **[ANIM]** scrolling
- [ ] P2 cable car / gondola **[ANIM]**
- [ ] P2 mine cart + rails (straight, curve, switch track **[ANIM]**)
- [ ] P2 escalator / travelator **[ANIM]**
- [ ] P2 dumbwaiter / freight hoist **[ANIM]**
- [ ] P2 zipline anchor + trolley **[ANIM]**
- [ ] P3 teleporter / jump pad **[ANIM]** charge
- [ ] P3 rope bridge (physics-ready segments)
- [ ] P3 turntable / rotating room section **[ANIM]**

### 4.3 Industrial machines
- [ ] P1 gear assembly – modular gears that mesh **[ANIM]**
- [ ] P2 piston / hydraulic press **[ANIM]**
- [ ] P2 crane – gantry / tower / dock **[ANIM]** boom, hook
- [ ] P2 robotic arm (industrial, 4–6 axis) **[ANIM]**
- [ ] P2 forklift (also vehicle) **[ANIM]** forks
- [ ] P2 water wheel / windmill / wind turbine **[ANIM]**
- [ ] P2 forge – bellows / furnace / anvil **[ANIM]** bellows
- [ ] P2 printing press / loom / spinning wheel **[ANIM]**
- [ ] P2 drill rig / oil pumpjack **[ANIM]**
- [ ] P2 centrifuge / mixer / grinder **[ANIM]**
- [ ] P2 assembly line station **[ANIM]**
- [ ] P3 steam engine – stationary **[ANIM]** flywheel, pistons
- [ ] P3 clockwork mechanism / orrery **[ANIM]**
- [ ] P3 particle accelerator / reactor core **[ANIM]** emissive pulse
- [ ] P3 excavator / bucket-wheel (giant) **[ANIM]**

### 4.4 Defensive / weapon emplacements (no operator)
- [ ] P1 turret – auto / sentry **[ANIM]** idle scan, track, fire
- [ ] P2 mounted machine gun (tripod / pintle) **[ANIM]**
- [ ] P2 cannon – field / ship / fortress **[ANIM]** recoil
- [ ] P2 ballista / catapult / trebuchet **[ANIM]**
- [ ] P2 mortar / artillery piece **[ANIM]**
- [ ] P2 anti-air gun / flak **[ANIM]**
- [ ] P2 missile launcher pod **[ANIM]**
- [ ] P3 tesla tower / energy pylon **[ANIM]**
- [ ] P3 mine – land / naval / proximity **[ANIM]** arm
- [ ] P3 boiling oil pot / murder hole

### 4.5 Traps (dungeon / puzzle / stealth)
- [ ] P1 spike trap – floor / wall / ceiling **[ANIM]**
- [ ] P1 swinging blade / pendulum axe **[ANIM]**
- [ ] P2 dart / arrow wall trap **[ANIM]**
- [ ] P2 crushing wall / ceiling **[ANIM]**
- [ ] P2 rolling boulder + track
- [ ] P2 flame jet / fire trap **[ANIM]**
- [ ] P2 bear trap / snare **[ANIM]**
- [ ] P2 saw blade – floor track / wall **[ANIM]**
- [ ] P2 trapdoor pit **[ANIM]**
- [ ] P3 net trap / cage drop **[ANIM]**
- [ ] P3 flooding room valve / water gate **[ANIM]**

### 4.6 Security & surveillance
- [ ] P1 security camera **[ANIM]** sweep, detect
- [ ] P2 laser tripwire emitter pair
- [ ] P2 motion sensor / alarm bell / siren **[ANIM]** rotating beacon
- [ ] P2 security gate / turnstile / boom barrier **[ANIM]**
- [ ] P2 metal detector arch / x-ray scanner **[ANIM]** belt
- [ ] P3 retinal scanner / biometric pad

### 4.7 Non-humanoid mechanical units (props, not characters)
These are rigid-part machines, rigged like vehicles – within the agent's comfort zone.
- [ ] P2 drone – quad / survey / combat **[ANIM]** rotors, hover bob
- [ ] P2 robot arm on rail / ceiling gantry **[ANIM]**
- [ ] P2 cleaning bot / roomba-type **[ANIM]**
- [ ] P2 delivery bot (wheeled box) **[ANIM]**
- [ ] P2 spider/crawler mine-bot (multi-leg, simple IK) **[ANIM]**
- [ ] P3 mech – parts kit (legs, torso, arms, cockpit) for assembly **[ANIM]**
- [ ] P3 golem/automaton – clockwork (rigid parts only) **[ANIM]**

### 4.8 Ambient motion props (bring scenes to life)
- [ ] P1 fan – ceiling / desk / industrial **[ANIM]**
- [ ] P2 flag / banner (cloth or baked wave) **[ANIM]**
- [ ] P2 weather vane / wind chime **[ANIM]**
- [ ] P2 swinging sign / hanging lantern **[ANIM]**
- [ ] P2 rotating radar dish **[ANIM]**
- [ ] P2 blinking server rack / control panel (emissive anim)
- [ ] P2 clock tower mechanism **[ANIM]**
- [ ] P3 carousel / ferris wheel **[ANIM]**
- [ ] P3 oil derrick, pumping station **[ANIM]**

---

## 5. Modular environment kits (per style)

Each kit: walls (straight, corner in/out, T, end, window, door), floors, ceilings, stairs, ramps,
pillars, trims, roof pieces, and a broken/damaged variant set. Grid: 1 m, 2 m or 4 m – pick one per kit.

### 5.1 Interior kits
- [ ] P1 house interior (per era)
- [ ] P1 dungeon / catacomb / sewer
- [ ] P1 industrial / warehouse / factory
- [ ] P1 corridor kit (sci-fi station / office / bunker / castle hall)
- [ ] P2 office / lab / hospital
- [ ] P2 cave kit (rock walls, stalactites, tunnels)
- [ ] P2 temple / church / cathedral
- [ ] P2 shop / tavern / bar / restaurant
- [ ] P2 spaceship interior (bridge, engine room, cargo bay, airlock)
- [ ] P2 subway / metro / train interior
- [ ] P3 prison / asylum
- [ ] P3 mansion / palace / throne room
- [ ] P3 mine shaft (supports, rails, ladders)

### 5.2 Exterior kits
- [ ] P1 building facade kit (per era/style)
- [ ] P1 road / street kit – asphalt, cobblestone, dirt (straight, curve, junction, sidewalk, curb)
- [ ] P1 terrain dressing – rocks (S/M/L/cliff), boulders, debris
- [ ] P2 castle / fortress walls, towers, gatehouse
- [ ] P2 bridge kit (stone, wood, steel, rope)
- [ ] P2 docks / pier / harbor
- [ ] P2 rooftop kit (AC units, vents, water towers, antennas)
- [ ] P2 military base kit (bunkers, watchtowers, HESCO, tents)
- [ ] P2 ruins kit (broken columns, collapsed walls)
- [ ] P2 catwalk / scaffold / gantry kit
- [ ] P3 arena kit
- [ ] P3 space station exterior (truss, panels, docking ports)
- [ ] P3 floating islands / sky platforms

### 5.3 Nature (non-creature, non-character)
- [ ] P1 trees – 3–5 species per biome, + dead/burnt variants
- [ ] P1 bushes, grass clumps, flowers
- [ ] P1 rocks and cliffs per biome
- [ ] P2 logs, stumps, branches, fallen trees
- [ ] P2 biome packs: forest, desert, snow/tundra, jungle, swamp, volcanic, beach, alien
- [ ] P3 crystals / glowing fungi / magical flora

---

## 6. Tools & handheld utility items

### 6.1 By function (build per era)
- [ ] P1 hammer, mallet, sledge
- [ ] P1 axe (woodcutting), pickaxe, shovel
- [ ] P1 knife / utility blade
- [ ] P2 saw, chisel, wrench, screwdriver, pliers
- [ ] P2 crowbar / pry bar
- [ ] P2 fishing rod, net, trap
- [ ] P2 farming: hoe, rake, scythe, sickle, pitchfork, watering can
- [ ] P2 light source handheld (torch, lantern, flashlight)
- [ ] P2 rope, grappling hook **[ANIM]**
- [ ] P2 medical: bandage, medkit, syringe, potion, stim
- [ ] P2 lockpick set, keys, keycards
- [ ] P2 binoculars, spyglass, compass, map
- [ ] P2 radio / walkie-talkie / communicator
- [ ] P3 power tools: drill, chainsaw **[ANIM]**, angle grinder **[ANIM]**, welder
- [ ] P3 scanner / detector / tricorder-type **[ANIM]**
- [ ] P3 science gear: beakers, microscope, telescope, test tubes

### 6.2 Crafting stations (survival/RPG)
- [ ] P1 workbench (tiered: basic / advanced / master)
- [ ] P1 campfire / cooking station **[ANIM]** spit
- [ ] P2 forge + anvil + quench barrel
- [ ] P2 alchemy table / chemistry bench
- [ ] P2 sawmill / tanning rack / loom
- [ ] P2 storage chest tiers
- [ ] P2 fabricator / 3D printer (sci-fi) **[ANIM]**
- [ ] P3 enchanting table / rune altar **[ANIM]** float/glow

---

## 7. Vehicles (no drivers; seats with sit sockets)

Every vehicle: separate wheels/rotors/tracks, doors **[ANIM]**, steering, suspension pivots,
destroyed hulk variant, and sockets for exhaust/lights/weapons.

### 7.1 Land – historical
- [ ] P2 cart / wagon / hand cart
- [ ] P2 chariot (horse not included)
- [ ] P2 stagecoach / covered wagon
- [ ] P2 carriage / hansom cab
- [ ] P2 siege tower / battering ram **[ANIM]**
- [ ] P3 rickshaw / palanquin

### 7.2 Land – modern era (1900s–today)
- [ ] P1 car – sedan / hatchback / SUV / pickup
- [ ] P1 car – wreck/burnt hulk (cover + dressing)
- [ ] P2 sports car / muscle car / classic car (per decade)
- [ ] P2 van / bus / school bus / truck / semi + trailer
- [ ] P2 police car / ambulance / fire truck (generic, no real logos)
- [ ] P2 motorcycle / dirt bike / scooter / bicycle
- [ ] P2 ATV / buggy / golf cart / snowmobile
- [ ] P2 construction: excavator, bulldozer, dump truck, cement mixer, crane truck
- [ ] P2 farm: tractor, combine harvester, trailer
- [ ] P2 train: locomotive (steam/diesel/electric), passenger car, freight car, tram
- [ ] P2 military: jeep, APC, tank, artillery truck, humvee-type
- [ ] P3 race car (F-style, rally, kart, drag)
- [ ] P3 monster truck, lowrider (hydraulics **[ANIM]**)

### 7.3 Land – speculative
- [ ] P2 hover car / hover bike (cyberpunk / scifi)
- [ ] P2 rover / moon buggy
- [ ] P2 post-apoc scrap car / war rig (bolt-on armor kit)
- [ ] P2 steampunk walker / steam tractor
- [ ] P3 mech (from 4.7 parts kit)
- [ ] P3 tank – futuristic hover / tread

### 7.4 Water
- [ ] P2 rowboat / canoe / kayak
- [ ] P2 sailboat / sloop
- [ ] P2 galleon / frigate / brig (masts, sails **[ANIM]**, cannons)
- [ ] P2 longship
- [ ] P2 speedboat / jet ski / fishing trawler
- [ ] P2 cargo ship / tanker (large, with deck props)
- [ ] P2 warship / destroyer / submarine **[ANIM]** periscope
- [ ] P3 airboat, hovercraft, raft (survival)

### 7.5 Air
- [ ] P2 hot-air balloon, airship / zeppelin
- [ ] P2 biplane / WW2 fighter / bomber
- [ ] P2 jet fighter / airliner / cargo plane / private jet
- [ ] P2 helicopter – civilian / attack / transport **[ANIM]** rotors
- [ ] P2 drone (see 4.7)
- [ ] P3 glider, gyrocopter, ornithopter (steampunk)

### 7.6 Space
- [ ] P2 fighter / interceptor
- [ ] P2 shuttle / dropship **[ANIM]** landing gear, ramp
- [ ] P2 freighter / hauler
- [ ] P2 capital ship (modular sections)
- [ ] P2 escape pod, cargo pod
- [ ] P2 space station modules
- [ ] P3 rocket (atompunk / NASA-era) + launch tower
- [ ] P3 satellite, probe, asteroid mining rig **[ANIM]**

---

## 8. Weapons & combat props (held props, no character)

Weapons: separate magazine, bolt/slide, trigger, sights, attachments; `fire`, `reload`, `inspect`
clips; muzzle and ejection sockets.

### 8.1 Melee – by era
- [ ] P1 sword (short / long / great), dagger
- [ ] P1 axe (battle), mace, hammer, club
- [ ] P2 spear, halberd, polearm, staff
- [ ] P2 katana / wakizashi / nodachi
- [ ] P2 improvised (bat, pipe, machete, crowbar) – modern/post-apoc
- [ ] P3 energy sword / vibro blade (sci-fi)
- [ ] P3 chainsaw sword, flail **[ANIM]**

### 8.2 Ranged – pre-gunpowder & early
- [ ] P1 bow (short/long/recurve) **[ANIM]** draw + arrows + quiver
- [ ] P2 crossbow **[ANIM]**
- [ ] P2 sling, javelin, throwing knives/axes
- [ ] P2 flintlock pistol / musket **[ANIM]**
- [ ] P3 blunderbuss, hand cannon

### 8.3 Firearms – 1860 to modern
- [ ] P1 revolver, pistol
- [ ] P1 rifle (bolt / lever / semi / assault)
- [ ] P1 shotgun (pump / double-barrel)
- [ ] P2 SMG, LMG
- [ ] P2 sniper rifle
- [ ] P2 grenade, mine, explosives, C4 **[ANIM]**
- [ ] P2 rocket launcher
- [ ] P2 attachments: scopes, suppressors, grips, magazines, lasers
- [ ] P3 flamethrower, grenade launcher

### 8.4 Speculative weapons
- [ ] P2 laser pistol / rifle
- [ ] P2 plasma / railgun
- [ ] P2 ray gun (atompunk)
- [ ] P2 steampunk pressure rifle / gatling
- [ ] P3 magic staff / wand / orb / focus (fantasy)
- [ ] P3 alien weapon (organic forms)

### 8.5 Defensive & armor props (on stands, not worn)
- [ ] P2 shield – buckler / kite / tower / riot / energy
- [ ] P2 armor stand / mannequin with armor set
- [ ] P2 helmet set per era (display/pickup)
- [ ] P3 weapon rack, armory wall

---

## 9. Pickups, loot & world-UI props

- [ ] P1 coin / currency (gold, credit chip, bottle cap…)
- [ ] P1 health pickup (heart, medkit, potion)
- [ ] P1 ammo pickup (box, clip, energy cell)
- [ ] P1 key / keycard / key item
- [ ] P1 collectible token / star / gem / fragment **[ANIM]** spin+bob
- [ ] P2 power-up capsule / orb **[ANIM]**
- [ ] P2 loot chest tiers (common/rare/epic/legendary) **[ANIM]**
- [ ] P2 supply drop / airdrop crate + parachute **[ANIM]**
- [ ] P2 checkpoint / save point (bonfire, flag, terminal, statue) **[ANIM]**
- [ ] P2 quest marker objects (exclamation stone, waypoint beacon)
- [ ] P2 spawn pad / respawn beacon **[ANIM]**
- [ ] P2 interactable highlight variants (outline-friendly mesh)
- [ ] P3 resource nodes – ore vein, tree stump, crystal cluster, scrap pile (depletion states)
- [ ] P3 shrine / altar / buff station **[ANIM]**

---

## 10. Setting-unique props (beyond the archetypes)

### 10.1 prehistoric
- [ ] stone tools, spear, bone necklace, hide tent, cave paintings decal, standing stones, drying rack, fire pit with stones

### 10.2 ancient (Egypt / Greco-Roman / Mesopotamia / Mesoamerican)
- [ ] obelisk, sphinx-style statue (non-character statue OK), canopic jars, sarcophagus, papyrus scrolls
- [ ] amphora, column (Doric/Ionic/Corinthian), Roman bath fixtures, chariot, mosaic floor tiles, altar
- [ ] ziggurat steps, clay tablets, step-pyramid kit, ball-court ring, calendar stone, obsidian blades

### 10.3 medieval / viking / feudal Japan
- [ ] stocks/pillory, gallows, well, market stall, hay cart, haystack, butter churn, spinning wheel
- [ ] longhouse kit, runestone, drinking horn, mead hall props, longship
- [ ] torii gate, stone lantern, shoji screens **[ANIM]**, tatami, sake set, koi bridge, bonsai, scroll painting

### 10.4 age of sail / pirate
- [ ] ship's wheel **[ANIM]**, capstan **[ANIM]**, anchor + chain, rigging/ropes, crow's nest, cannon + balls + powder keg
- [ ] treasure chest, maps, sextant, spyglass, figurehead (statue), dock crane, rum barrels, plank

### 10.5 wild west
- [ ] saloon swing doors **[ANIM]**, hitching post, water trough, wanted poster, windmill pump **[ANIM]**
- [ ] railroad tracks, water tower, gold pan, sluice box, dynamite crate, cattle fence, wagon wheel, tumbleweed

### 10.6 victorian / steampunk / dieselpunk
- [ ] gas lamp, pneumatic tube station **[ANIM]**, telegraph **[ANIM]**, gramophone **[ANIM]**
- [ ] pressure gauges, boilers, brass pipes, goggles (display), airship gondola, cog wall **[ANIM]**
- [ ] diesel generator, riveted bulkhead doors **[ANIM]**, searchlight, propaganda posters

### 10.7 WW1 / WW2
- [ ] trench kit (duckboards, firing step, sandbags), barbed wire, field telephone, radio set
- [ ] ammo crates, jerrycans, field tent, mess kit, helmets, gas mask (display), map table
- [ ] AA gun, searchlight, pillbox, bunker door **[ANIM]**, Czech hedgehog, parachute

### 10.8 atomic 50s / cold war / 80s / 90s
- [ ] jukebox **[ANIM]**, diner booth, soda fountain, chrome toaster, tube TV, rotary phone
- [ ] fallout shelter kit, reel-to-reel computer **[ANIM]**, Geiger counter, missile silo hatch **[ANIM]**
- [ ] arcade cabinet (generic designs) **[ANIM]** screen, boombox, VHS, cassette, beige PC, pager, flip phone

### 10.9 modern
- [ ] vending machine **[ANIM]**, ATM, kiosk, payphone, mailbox, fire hydrant, dumpster **[ANIM]** lid
- [ ] traffic light **[ANIM]**, parking meter, bus stop, bench, trash can, newspaper box
- [ ] laptop, phone, TV, server rack, printer, office chair **[ANIM]** spin, coffee machine
- [ ] gas pump, shopping cart, crowd barrier, construction kit (scaffold, cones, jackhammer)

### 10.10 cyberpunk / near future
- [ ] holo-billboard, neon kanji-style signs (original text), vending noodle stall, data terminal
- [ ] cyber-surgery chair **[ANIM]**, drone dock **[ANIM]**, EV charger, smart lock, hologram projector **[ANIM]**
- [ ] augment display case, rain gutter kit, AC unit cluster, cable bundles, capsule hotel pod **[ANIM]**

### 10.11 sci-fi (hard / opera / alien)
- [ ] airlock **[ANIM]**, cryo pod **[ANIM]**, medbay scanner **[ANIM]**, cargo loader, oxygen canisters
- [ ] reactor core **[ANIM]**, holo-table **[ANIM]**, pilot seat, control consoles, fuel cells
- [ ] alien artifacts, alien pods (non-creature), organic doors **[ANIM]**, energy barriers

### 10.12 post-apocalyptic / zombie
- [ ] scrap wall kit, rusted car hulks, barricade kit, makeshift turret, rain catcher, generator rig
- [ ] radiation sign, gas mask (display), quarantine tape/fencing, military checkpoint, tent camp, burn barrels

### 10.13 fantasy (high / dark / dwarven / elven / magitech)
- [ ] magic circle / summoning floor (emissive), crystal pylon **[ANIM]**, spellbook on lectern **[ANIM]**
- [ ] alchemy set, cauldron **[ANIM]** bubble, enchanted weapon display, portal frame **[ANIM]**
- [ ] dwarven rune door **[ANIM]**, mine cart, forge-hall machinery, ale kegs
- [ ] elven tree-house kit, moonwell, crystal lamps; magitech engines with crystal cores **[ANIM]**
- [ ] dark fantasy: torture rack, iron maiden **[ANIM]**, gibbet cage **[ANIM]**, cursed idol, bone throne

### 10.14 horror
- [ ] hospital gurney **[ANIM]**, wheelchair, IV stand, flickering fluorescent light, morgue drawer **[ANIM]**
- [ ] music box **[ANIM]**, rocking chair **[ANIM]**, old TV static (emissive), dollhouse, ritual circle
- [ ] crypt tomb **[ANIM]** lid, candelabra, chains, meat hooks, padded cell kit

### 10.15 underwater / Atlantis
- [ ] diving bell **[ANIM]**, submarine hatch **[ANIM]**, coral clusters, sunken ship hull, treasure, oxygen station
- [ ] bioluminescent plants, ancient pillars, water-pressure doors **[ANIM]**

---

## 11. Genre packs (gameplay-specific, any style)

### 11.1 Shooter
- [ ] cover set (all heights), destructible cover, ammo/weapon crates, killhouse targets **[ANIM]** pop-up
- [ ] capture point / flag **[ANIM]**, bomb site + bomb **[ANIM]**, spawn room door

### 11.2 Survival / extraction / battle royale
- [ ] loot containers (searchable), extraction beacon **[ANIM]**, storm/zone pylon
- [ ] shelter tiers, rain collector, dryer rack, crop plot, trap kit, sleeping bag, tent **[ANIM]** pitch

### 11.3 RPG / dungeon
- [ ] merchant stall, quest board, crafting stations (6.2), dungeon door with keyholes **[ANIM]**
- [ ] boss gate **[ANIM]**, loot pile, mimic-style chest (prop variant only) **[ANIM]**, waypoint stone

### 11.4 Action-adventure / traversal
- [ ] climbable ledges, ladders, ropes, zipline, swing pole, crawlspace vent **[ANIM]**, breakable wall

### 11.5 Horror
- [ ] hiding spots (locker, wardrobe, under-bed), generator puzzle **[ANIM]**, fuse/battery items, scare props **[ANIM]** (falling objects, slamming doors)

### 11.6 Stealth / heist
- [ ] vault + drill rig **[ANIM]**, display cases (alarm), loot bags, money stacks, gold bars, art pieces (original)
- [ ] guard post, light switches, cameras (4.6), vents, keycard doors

### 11.7 Racing
- [ ] track kit (asphalt, dirt, kerbs, ramps, loops), barriers, tire stacks, start/finish gantry **[ANIM]** lights
- [ ] checkpoint arch, boost pad **[ANIM]**, pit lane equipment, grandstand, flags, cones

### 11.8 Flight / space sim
- [ ] runway kit, hangar **[ANIM]** doors, control tower, fuel truck, ring gates, asteroid set, space debris

### 11.9 Platformer / casual
- [ ] bounce pad **[ANIM]**, moving/falling/crumbling platforms **[ANIM]**, spring, cannon launcher **[ANIM]**
- [ ] spinning hammer **[ANIM]**, rotating bar **[ANIM]**, collectibles, goal flag **[ANIM]**, checkpoints, hazard blocks

### 11.10 Puzzle / escape room
- [ ] pushable block, pressure plate, mirror reflector **[ANIM]** rotate, laser emitter/receiver
- [ ] rotating pipe tiles **[ANIM]**, gear puzzle wall **[ANIM]**, combination lock, sliding tile puzzle, statue-rotate puzzle **[ANIM]**

### 11.11 Tower defense
- [ ] tower bases + upgrade tiers (arrow, cannon, magic, laser, frost, tesla) **[ANIM]**, path tiles, goal gate, spawn portal

### 11.12 RTS / city builder / colony sim
- [ ] building sets per era with construction stages (foundation → scaffold → complete → damaged)
- [ ] resource props (logs, ore, stockpiles), farm plots, walls & towers, roads, bridges, production buildings **[ANIM]**

### 11.13 Farming / cozy life sim
- [ ] crops with growth stages, sprinkler **[ANIM]**, beehive, chicken coop, barn **[ANIM]** doors, silo, scarecrow
- [ ] fishing dock, garden decor, furniture sets, cooking appliances, shipping bin **[ANIM]**

### 11.14 Management / tycoon
- [ ] shop fixtures, cash register **[ANIM]**, kitchen appliances, hotel room kit, rides (coaster track kit, spinner) **[ANIM]**

### 11.15 Sports
- [ ] balls (soccer, basketball, football, baseball, tennis, golf, hockey puck), goals/hoops/nets **[ANIM]**
- [ ] field/court kits, stadium seating, scoreboard (emissive), equipment (bats, rackets, clubs, sticks), bowling pins

### 11.16 Party / arcade
- [ ] minigame props (buzzers **[ANIM]**, wheels **[ANIM]**, podiums), confetti cannons, trophy, prize capsules

### 11.17 Fighting / arena
- [ ] arena floor kits, destructible stage props, ring ropes/posts, cage panels

### 11.18 Rhythm / music
- [ ] speakers **[ANIM]** pulse, DJ deck **[ANIM]**, stage lights **[ANIM]**, instruments, note-gate props

### 11.19 Board / card / tabletop
- [ ] game tables, dice (d4–d20), cards, chips, tokens, meeples-style pawns, board tiles, hex tiles, card box

### 11.20 Mech / vehicle combat
- [ ] mech part kit (4.7), weapon hardpoints, repair bay **[ANIM]**, hangar gantry **[ANIM]**

### 11.21 Factory / automation
- [ ] conveyor network (4.2), splitter/merger **[ANIM]**, inserter arm **[ANIM]**, smelter **[ANIM]**, assembler **[ANIM]**
- [ ] storage silos, pipes + pumps **[ANIM]**, power poles, solar panels, miners **[ANIM]**, trains & stations

---

## 12. Materials & shared resources (build alongside assets)

- [ ] Trim sheet + tiling material set per style tag (wood, metal, stone, plastic, fabric, glass, concrete, brick)
- [ ] Decal sets: grime, rust, scratches, blood-free damage, graffiti (original), labels, warning stripes
- [ ] Emissive/glow material presets (neon, holo, magic, screen)
- [ ] Damage overlays and burnt/charred material variants
- [ ] Color palette files for `lowpoly` / `toon` / `toy`
- [ ] Shared VFX sockets library (smoke, sparks, fire, steam, muzzle flash, magic glow) – props only define sockets

---

## 13. Rules for the agent

- No real brands, logos, trademarked designs, or recreations of props from specific existing games/films. Use original designs and generic shapes.
- Reuse first: build a base mesh once, then make style variants by swapping materials and adding/removing details.
- Mark each finished item with `[x]` and record its asset ID and file path in the library index.
- If an item needs a character (rider, operator, wearer), build only the prop with a socket where the character would go.
