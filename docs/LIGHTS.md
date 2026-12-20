# Local lights

Lamps, torches, candles, street lights, spot lights, lanterns, neon signs and the glow of fires. A light is
carried by an entity (it moves and turns with it), or comes from a glowing particle effect (fire, campfire,
explosion). Up to `max_lights` (4096; the presets set 512 to 4096) shade each frame, chosen by how close their
reach comes to the view; the rest wait their turn. The lights are sorted into clusters of the view on the GPU, so
each pixel shades only the few that reach it: a city at night can have thousands of street lights, signs and fires
lit at once (see [RENDERING.md](RENDERING.md#local-lights-clustered)). They light every surface (ground, trees,
grass, entities, particles) but cast no shadows.

Brightness is measured against the sun: `brightness: 1` lights a surface 1 m away as the noon sun does. Light
falls off with the square of the distance and fades to nothing at `range`.

## Presets

| preset | brightness | range | notes |
|---|---|---|---|
| `lamp` | 1 | 12 m | warm, every way |
| `torch` | 0.6 | 10 m | orange, flickers |
| `candle` | 0.12 | 4 m | flickers |
| `street` | 5 | 22 m | spot, 120 degrees, shines down |
| `spot` | 8 | 30 m | white spot, 40 degrees |
| `lantern` | 0.5 | 9 m | slight flicker |
| `neon` | 0.8 | 6 m | pink |
| `campfire` | 1.5 | 14 m | orange, flickers, 0.5 m up |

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
in the entity's own frame), `flicker` (0 steady to 1 guttering), `on`. The entity field is `light`, so scenes and
saves keep lights.

Particle effects with a `light` value cast light while they burn: `fire` (and so `campfire`) and `explosion`
by default. Any effect can: `spawn_particles {preset: "magic", style: {light: 0.5}}`.

## Scripts

    light_on(id, true)                  switch on (gives the entity a lamp if it has none) or off
    set_light(id, brightness, range)
    set_light_color(id, r, g, b)        0..1 each

For example a lamp that comes on at dusk:

    fn update(dt) {
        light_on(ID, sun_elevation() < 2.0);
    }

## Limits

- No shadows from local lights.
- At most `max_lights` (4096) lights per frame. With `clustered_lights` off, or for points outside the view, the 64
  nearest.
- Lights live in the frame of the body they are on; lights on other bodies do not light the one you are on.
