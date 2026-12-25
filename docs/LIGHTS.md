# Local lights

Lamps, torches, candles, street lights, spot lights, lanterns, neon signs and the glow of fires. A light is
carried by an entity (it moves and turns with it), or comes from a glowing particle effect (fire, campfire,
explosion). Up to `max_lights` (4096; the presets set 512 to 4096) shade each frame, chosen by how close their
reach comes to the view; the rest wait their turn. The lights are sorted into clusters of the view on the GPU, so
each pixel shades only the few that reach it: a city at night can have thousands of street lights, signs and fires
lit at once (see [RENDERING.md](RENDERING.md#local-lights-clustered)). They light every surface (ground, trees,
grass, entities, particles), and those with `shadows` cast shadows ([Shadows](#shadows)).

Brightness is measured against the sun: `brightness: 1` lights a surface 1 m away as the noon sun does. Light
falls off with the square of the distance and fades to nothing at `range`.

## Presets

| preset | brightness | range | shadows | size | notes |
|---|---|---|---|---|---|
| `lamp` | 1 | 12 m | yes | 0.1 m | warm, every way |
| `torch` | 0.6 | 10 m | yes | 0.08 m | orange, flickers |
| `candle` | 0.12 | 4 m | no | 0.02 m | flickers |
| `street` | 5 | 22 m | yes | 0.15 m | spot, 120 degrees, shines down |
| `spot` | 8 | 30 m | yes | 0.1 m | white spot, 40 degrees |
| `lantern` | 0.5 | 9 m | yes | 0.08 m | slight flicker |
| `neon` | 0.8 | 6 m | no | 0.3 m | pink |
| `campfire` | 1.5 | 14 m | yes | 0.4 m | orange, flickers, 0.5 m up |

## Agents

```
spawn_light {position: [12, -40], preset: "street"}                  # [x, z]: a bulb 2.5 m above the ground
spawn_light {position: [12, 55, -40], preset: "lamp", light: {color: "#80b0ff"}}
set_light   {id: 7, preset: "torch", offset: [0, 0.6, 0]}             # give any entity a light
set_light   {id: 7, brightness: 2, on: false}                         # change it; {id, remove: true} takes it away
list_lights {}                                                       # also: drawn, max, clustered
light_presets {}
```

Fields: `color` (#rrggbb), `brightness`, `range` (m), `spot` (full cone angle in degrees, 0 = every way),
`direction` (spot direction in the entity's own frame, default straight down), `offset` (where the light sits
in the entity's own frame), `flicker` (0 steady to 1 guttering), `on`, `dusk` (lit only after dark, as street lamps are), `shadows` (casts shadows), `size` (radius of
the glowing part in metres, 0 to 2: the larger, the softer its shadows). The entity field is `light`, so scenes and
saves keep lights.

Particle effects with a `light` value cast light while they burn: `fire` (and so `campfire`) and `explosion`
by default. Any effect can: `spawn_particles {preset: "magic", style: {light: 0.5}}`. Their light casts shadows.
Vehicle lamps (headlights, brake lights) do not: they sit inside the car's own glass and housing.

## Shadows

With the `local_shadows` setting on (the default), lights with `shadows` cast shadows. How depends on the GPU
(details in [RENDERING.md](RENDERING.md#shadows-of-local-lights)):

- **GPUs that ray trace** (with `raytracing` on): at every pixel the shadow-casting lights that light it most, at most
  `local_shadow_lights` (default 4), each get one ray to a random point of the light. The ground, the entities and the
  plants (leaves cut out) cast. Edges are soft by the light's `size`; the picture averages the rays over frames.
- **Other GPUs** (or `raytracing` off): the nearest shadow-casting lights in view, at most `local_shadow_maps`
  (default 4), get shadow maps: six faces of 512 x 512 for a point light, one map for a spot of up to 150 degrees.
  The entities and the near ground cast; plants, roads and paving do not. The maps are drawn again only when the light
  or an entity in its reach moves, at most 12 faces a frame. Farther lights light unshadowed.

```
set_light {id: 7, shadows: false}                  # this lamp casts none
set_light {id: 7, size: 0.4}                       # softer edges
set_settings {local_shadows: false}                # none at all
set_settings {local_shadow_lights: 2, local_shadow_maps: 2}
```

`get_state` `render.local_shadows` says what the renderer does this frame: `mode` (off, rays or maps), lights with
`maps` and the `faces` drawn.

## Rooms

Furnished rooms near the camera are lit as rooms, not by one point light: every lamp counts as a glowing area, every
window lets in the sky and the lit ground outside, light bounces between floor, walls and ceiling in their colours,
corners and the floor under furniture lie in shade, and smooth floors mirror windows and lamps. What a room is made of
stands in its lamp entity's `light.room` (written by `plan_building` and the planners of towns; see src/roomlight.rs).
The nearest 64 rooms within 90 m are done this way; the others keep the plain light. In such a room other lights count
only when they stand in the room themselves: a street lamp no longer shines through the wall. Switch the light off
(`set_light {id, on: false}`) and the room goes back to the light that finds its way in from the sky.

## Scripts

    light_on(id, true)                  switch on (gives the entity a lamp if it has none) or off
    set_light(id, brightness, range)
    set_light_color(id, r, g, b)        0..1 each

For example a lamp that comes on at dusk:

    fn update(dt) {
        light_on(ID, sun_elevation() < 2.0);
    }

## Limits

- Shadows: with ray tracing only the brightest `local_shadow_lights` shadow-casting lights at a pixel are shadowed; with
  shadow maps only the nearest `local_shadow_maps` lights, and plants cast no shadows there. A light sitting inside a
  closed mesh (a lamp head with no opening) is shadowed by it beyond 0.15 m: give such lights `shadows: false`.
- At most `max_lights` (4096) lights per frame. With `clustered_lights` off, or for points outside the view, the 64
  nearest.
- Lights live in the frame of the body they are on; lights on other bodies do not light the one you are on.
