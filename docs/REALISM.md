# Judging the picture against photographs

The bar for the default look is that you cannot tell a picture from a photograph. `tools/realism` holds a fixed set of
views to measure that by: town, city, road, room, face, car, wood, grassland, mountain and sea, at noon, at sunset, at
night, under cloud and in rain. The same places are looked at again with every build.

```bash
python3 tools/realism/judge.py list                                        # the views and what each is there to show
python3 tools/realism/judge.py shoot target/release/autbot shots/after     # all of them, plus sheet.jpg
python3 tools/realism/judge.py shoot target/release/autbot shots/after --only face_man_noon,car_rain
python3 tools/realism/judge.py compare shots/before shots/after shots/diff # old beside new, most changed first
```

Python 3 and Pillow are needed. The engine starts once per group of views (`start`: the default start world, `city`: the
same with a city of 300,000), which takes some minutes the first time. Views that are already in the folder are kept, so a
stopped run goes on where it was; `--again` takes them anew. `--with <command>` runs the engine through a queue for a
shared graphics card. `--preset` and `--set key=value` go to the engine: judge the preset people play with (`high`), and
a slow one for stills to see what more detail would bring:

    --preset ultra --set render_scale=2 --set sharpen=0.15 --set ground_distance=400 --set entity_min_pixels=0.5

## Views

`views.json` lists the light (hour and weather) and the views. A view stands at a point (`at`), on the nearest road of a
kind (`road`), in the middle of the wide street with the longest view near a point (`avenue`), across from the longest row of shops near a point (`shops`), in the thick of a wood (`woods`, of one `biome` if named) or in the
corner of a furnished room of a building made for it (`inside`). `stand` puts people, cars and balls of a material before the camera, `live`
lets the town's own people and traffic come first.
Add views freely, but do not move one to hide a fault: the point is to see the same place again.

## Judging

Look at the picture, not at the change that was made. Put a photograph of a similar place beside it, taken at the same
time of day with a similar lens, and ask what gives the picture away first. In order of how much they usually hurt:

1. **Light and contact.** Do things darken the ground they stand on? Are corners, eaves and recesses dark? Does the light
   have one direction and one colour temperature, and the shade another?
2. **Emptiness.** Count the things in the photograph that the picture does not have.
3. **Colour.** Most of a photograph is muted. One pure colour over a whole surface is paint in a drawing.
4. **Repetition.** Same size, same spacing, same shade, same angle.
5. **Edges and scale.** Razor edges, details that are too large, surfaces that go from crisp to blurred in a ring.
6. **Broken things.** Holes, floating or sunken objects, flicker: rare, but one is enough.

Reference photographs stay out of the repository unless their licence allows them in. `compare --photos <folder>` puts
`<folder>/<view>.jpg` beside the pictures.
