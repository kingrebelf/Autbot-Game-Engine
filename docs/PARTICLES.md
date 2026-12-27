# Particles

Smoke, fire, sparks, dust, steam, splashes, explosions, magic and more, on the body the player is on. An
emitter makes particles by a preset; any field of the preset can be changed. Particles are simulated on the
CPU: gravity of the body, drag towards the wind (the `wind` setting, weaker near the ground), slow eddies, the ground
under the emitter. At most 32,768 particles are drawn (the nearest), from at most 256 emitters.

They are drawn as quads that face the camera, sorted far to near, and look like what they are (`kind`): a puff of
smoke is a cut through billowing 3D noise that churns, spreads and breaks up as it ages; it shades itself, lights up
at the edges against the sun, takes the light of the sky, of lamps and of its own fire, stands in the shadow of
hills and clouds, and thins out where it meets the ground, a wall or the camera. Flames lick upwards and pale towards
their hot core. Sparks and drops are streaks as long as they move while a shutter is open. The light is worked
out at the corners of a quad, so thick smoke costs a few texture reads a pixel and layer (shaders/particle.wgsl).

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
| `splash` | water thrown up and falling back: drops, white water, mist (three emitters, burst) |
| `explosion` | flash, rolling fireball that cools to dark smoke, sparks, a ring of dust where the ground is near, a column that lingers (six emitters, burst) |
| `blaze` | a car or a building on fire: tall flames, thick smoke lit from below, embers (three emitters) |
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
the body's; negative rises), `drag` (per second), `wind` (share of the wind that carries it, 0 to 1), `turbulence`
(speed of the eddies that stir it, m/s), `drift` [x, y, z] m/s (on top of the wind), `size` [birth, death] m,
`color` [birth, death] as `#rrggbbaa` (alpha is opacity), `glow` (light given off), `additive` (0 covers, 1 adds
light), `spin` (degrees per second), `bounce` (off the ground under the emitter; -1 passes through), `duration`
(0 = until stopped), `max` (particles alive), `kind` (`puff`, `flame`, `spark`, `drop`, `disc`, `chip`, `leaf`, `mist`),
`heat` (the share of its life a puff glows as a fireball before it is smoke), `flatten` (0 to 1: 1 sends particles out
along the ground, and only where the ground is near). One colour or one number stands for both ends.

**Presets of several emitters** (`campfire`, `blaze`, `splash`, `explosion`) take changes as one thing: `size`, `speed`,
`life`, `radius`, `light`, `rate` and `burst` scale every part in the same proportion, `wind`, `drift` and `turbulence`
go to all of them, and the other fields change the main part (the first id returned). An explosion with twice the
preset's `size` is twice as large throughout, with its sparks still sparks.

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
