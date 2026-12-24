# archlab

A small crate that plans and draws architect towns, buildings and interiors without the engine: it builds in
seconds and renders a whole town to a PNG in about two, on the CPU. Use it to iterate on `src/architect/`, then
check the result in the engine (materials here are rough stand-ins for `shaders/entity.wgsl`).

    tools/archlab/sync.sh . /tmp/lab-src      # or run it in place, as below
    cd tools/archlab && ./sync.sh ../.. . && cargo run -- town '{"settlement":"town","population":3000,"seed":4,
      "shots":[{"eye":[0,14,60],"look":[0,2,0],"out":"out/a.png"}]}'
    cargo run -- building '{"building":"town_hall","shots":[{"eye":[-25,8,-40],"look":[0,5,0],"out":"out/b.png"}]}'
    cargo run -- interior '{"building":"suburban_house","shots":[{"eye":[5,14,16],"look":[5,0,5],"out":"out/c.png"}]}'

`sync.sh` copies the planner's modules in; run it after every edit. `ground` is `valley` (default) or `flat`.
Town camera points are offsets from the centre with height above the ground; interior points are metres from the
building's front left corner at floor level.
