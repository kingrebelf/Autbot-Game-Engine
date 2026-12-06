# Particles

Smoke, fire, sparks, dust, steam, splashes, explosions, magic and more, on the body the player is on. An
emitter makes particles by a preset; any field of the preset can be changed. Particles are simulated on the
CPU (gravity of the body, drag, drift, the ground under the emitter) and drawn as soft discs that face the
camera, lit by the sun and sky like everything else, sorted far to near. Smoke covers what is behind it;
fire, sparks and magic add light. At most 32,768 particles are drawn (the nearest), from at most 256 emitters.

## Presets

`particle_presets` lists them with every field.

| preset | what |
|---|---|
| `smoke` | grey smoke rising and spreading |
| `fire` | flames: bright, rising, short-lived |
| `campfire` | fire, sparks and a little smoke (three emitters) |
| `sparks` | hot sparks flung out, falling and bouncing |
| `dust` | a puff thrown up from the ground (burst) |
| `steam` | white steam rising and fading quickly |
| `splash` | water thrown up and falling back (burst) |
| `explosion` | a fireball with smoke (burst) |
| `magic` | floating motes of coloured light |
| `fireflies` | small glowing insects over an area |
| `leaves` | leaves drifting down |
| `snow` | snowflakes over an area around the emitter |
| `waterfall_mist` | spray and mist |
| `blood` | a short spray of dark red droplets (burst) |

Bursts run for a moment and remove themselves when their particles are gone (event `particles_finished`).
The others run until stopped or until their `duration`.

## Agents

```
spawn_particles  {preset: "campfire", position: [12, -40]}             # [x, z] sits on the ground
spawn_particles  {preset: "smoke", position: [12, 55, -40], style: {rate: 40, color: ["#30302cc0", "#80807c00"]}}
spawn_particles  {preset: "fire", entity: 7}                           # follows entity 7
update_particles {id: 3, style: {rate: 5}}                             # or {running: false}
stop_particles   {id: 3}   # or {all: true}; add now: true to remove the particles at once
list_particles   {}
```

Style fields: `rate` (per second), `burst` (at the start), `life` [min, max] s, `speed` [min, max] m/s,
`direction`, `spread` (cone half-angle, degrees; 180 every way), `radius` (start disc), `gravity` (multiple of
the body's; negative rises), `drag` (per second), `drift` [x, y, z] m/s (wind), `size` [birth, death] m,
`color` [birth, death] as `#rrggbbaa` (alpha is opacity), `glow` (light given off), `additive` (0 covers, 1 adds
light), `spin` (degrees per second), `bounce` (off the ground under the emitter; -1 passes through), `duration`
(0 = until stopped), `max` (particles alive). One colour or one number stands for both ends.

## Scripts

    particles(preset, x, y, z)      start an effect at a place
    particles_on(preset, id)        an effect that follows an entity
    stop_particles(emitter_id)

For example a torch that lights when the player comes near:

    fn update(dt) {
        if distance_to_player(ID) < 8.0 && get_data(ID, "lit") != true {
            particles_on("fire", ID);
            set_data(ID, "lit", true);
        }
    }

## Limits

- Only effects with a `light` value light their surroundings (fire, campfire, explosion by default; see [LIGHTS.md](LIGHTS.md)). Particles cast no shadows.
- The ground under each emitter is taken as flat for bouncing.
- No textures or flipbooks yet: every particle is a soft disc.
- Particles exist only on the body the player is on.
