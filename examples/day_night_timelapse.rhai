// Day-night timelapse (global script).
//
// Runs a full day every 96 seconds and dims every entity tagged "lantern"
// during daylight.
//
// Install:  load examples/day_night_timelapse.json        (in-game console)
//      or:  powershell -File examples\install_script.ps1 -File examples\day_night_timelapse.rhai
// Stop:     powershell -File examples\install_script.ps1 -File examples\day_night_timelapse.rhai -Remove
//           then type  timescale 0  in the console to freeze the sun.
//
// Notes on the scripting API that this example works around:
//  - Scripts cannot read the time of day. The script therefore sets the hour
//    once from time() (seconds since the engine started) and derives the same
//    hour from time() afterwards, so it needs no stored state.
//  - Every cmd() prints its result to the console. Call it from init(), not
//    from update(), or the console log fills with one line per frame.
//  - Script functions want floats: write 6.0, not 6.

fn init() {
    // 0.25 hours per second = 900 game seconds per real second.
    let hour = (5.0 + time() * 0.25) % 24.0;
    cmd(`time ${hour}`);
    cmd("timescale 900");
    log("timelapse started: one day every 96 seconds");
}

fn update(dt) {
    let hour = (5.0 + time() * 0.25) % 24.0;

    // Lanterns look "off" in daylight: emissive light is colour x emissive,
    // so a dark colour switches the lamp off. At night the warm colour is
    // restored (a lantern's own script, if it has one, runs first each frame).
    let night = hour < 6.0 || hour > 18.5;
    for id in tagged("lantern") {
        if night {
            set_color(id, 1.0, 0.6, 0.22);
        } else {
            set_color(id, 0.10, 0.09, 0.08);
        }
    }
}
