# Game UI

A game made with Autbot can put its own interface on screen: text, panels, bars, dialogue with choices, an objective
tracker, money and ammunition counters, wanted stars, notices, headlines and markers on places in the world. Agents do it
with tools, scripts with a few functions. Widgets are drawn under the engine's own HUD (FPS, minimap, console)
and they appear in screenshots, so an agent can check its interface by looking.

## Widgets

Every widget has an `id` you choose (letters, digits, `_`, `-`, `.`; up to 64) and these fields:

| field | default | meaning |
|---|---|---|
| `kind` | `text` | see [Kinds](#kinds) |
| `anchor` | `top_left` | `top_left`, `top`, `top_right`, `left`, `center`, `right`, `bottom_left`, `bottom`, `bottom_right` |
| `offset` | `[20, 20]` | pixels from the anchor on a 1080p screen, `+x` right and `+y` down; scaled with the window |
| `size` | `[300, 24]` | width and height of a bar, or the smallest size of a panel, at 1080p (a panel grows to fit its text; text sizes itself) |
| `text` | `""` | up to 2000 characters; `\n` starts a new line. Lines too long for the window (or for `width`) are wrapped |
| `title` | `""` | the line above the text: speaker, mission, headline or weapon, by kind |
| `icon` | `""` | a picture by name (below), for `icon`, `marker` and `notice`, and beside a `bar` |
| `items` | `[]` | rows of a `tracker` or choices of a `dialogue` |
| `width` | `0` | wrap lines longer than this many pixels at 1080p (0: the window's width) |
| `align` | `left` | how several lines sit: `left`, `center`, `right` |
| `color` | `#ffffff` | `#rgb`, `#rrggbb` or `#rrggbbaa`; the text colour, or the fill of a bar (a bar's label is white) |
| `background` | none | a box behind the widget: a panel's fill, or a bar's track (dark by default) |
| `scale` | `1` | text size, 0.25 to 8 |
| `value`, `max` | `0`, `1` | how full a bar is, how many stars are lit, the number of a counter, rounds in a clip, how far a hold is |
| `timer` | none | tracker: seconds shown as a clock (red under ten) |
| `flash` | `false` | blinks: stars while the police search, a bar that is nearly empty, a weapon being reloaded |
| `position`, `snap_to_ground`, `route` | | marker: `[x, y, z]`, whether `y` is the height over the ground, and whether the minimap draws the way there |
| `fade_in` | `0` | seconds over which it appears |
| `visible` | `true` | hide without removing |
| `seconds` | `0` | removes itself after this many seconds; 0 stays |
| `layer` | `0` | higher layers draw on top |

At most 512 widgets. Wrong fields are refused with a "did you mean". Nothing leaves the window at any size: long
text wraps, and a widget that would stick out is moved in.

### Kinds

| kind | what it is |
|---|---|
| `text`, `panel`, `bar` | plain text, a filled box, and a box filled to `value / max` with its `text` as a label. A bar glides to a new value and leaves the piece just lost lit for a moment |
| `icon` | one picture |
| `prompt` | a button prompt or short message on a plate; with `value` above 0 a line under it fills (a button being held). Prompts never cover each other or a dialogue: they move up |
| `dialogue` | `title` is the speaker, `text` the line, `items` the choices `[{text, action}]` with the button of each `action`. `value / max` is the time left to choose, drawn as a shrinking line |
| `tracker` | `title` is the mission, `text` the objective, `items` its goals `[{text, done, optional, count, of, distance}]`: a tick when done, `3/5` with a bar when counted, or metres to go |
| `stars` | `value` of `max` stars lit |
| `counter` | a number that rolls to its new value and shows the change beside it (`+$450` in green, `-$200` in red); `text` stands before the number |
| `ammo` | `title` is the weapon, `value` the rounds loaded, `max` a full clip (a nearly empty one turns red), `text` the reserve |
| `notice` | a line in the feed at the left edge, with `icon`, `title` and `text`; use `ui_notify` |
| `banner` | a headline across the screen: mission complete, mission failed |
| `marker` | a picture on a place in the world, with its distance. Out of view it waits at the edge of the screen with an arrow that points to it. It is on the minimap too |

Icons: `star`, `star_outline`, `waypoint`, `heart`, `shield`, `bolt`, `bullet`, `chat`, `flag`, `bag`, `up`, `warning`,
`crosshair`, `person`, `circle`, `clock`, `car`, `lock`, `check`, `cross`.

    ui_show {id: "quest", kind: "tracker", anchor: "top_right", offset: [-24, 80], title: "Night shift",
             text: "Load the van", items: [{text: "Crates", count: 3, of: 5}, {text: "Reach the gate", distance: 140}]}
    ui_show {id: "gate", kind: "marker", position: [120, 2, -40], snap_to_ground: true, route: true, color: "#ffd166"}

The player sets the size of the HUD (`hud_scale`) and of dialogue (`subtitle_scale`) in the Esc menu; both apply to
every widget, so a game needs to do nothing for it. Letters with accents (Latin-1) are drawn; other scripts are not yet.

A game that uses the gameplay framework gets a finished HUD made of these: see [GAMEPLAY.md](GAMEPLAY.md#the-hud).

## Button prompts

Text in any widget (text, panel, bar label, toast) may hold tokens that are drawn as the key or pad button for the
device the player is using. When the player puts down the mouse and picks up a pad, every prompt changes with them.

| Token | Keyboard and mouse | Xbox | PlayStation |
|---|---|---|---|
| `{jump}` (any action, built-in or `define_action`) | `Space` key cap | green `A` | blue cross |
| `{interact}` bound to `key:e` and `pad:west` | `E` | blue `X` | pink square |
| `{primary}` | mouse, left button lit | `RT` | `R2` |
| `{move}` / `{look}` | `WASD` / mouse | left / right stick | left / right stick |
| `{menu}` | `Esc` | Menu button | `OPTIONS` |
| `{key:f}`, `{pad:north}`, `{mouse:right}` | that one control | | |

Nintendo pads show their own letters (`B` at the bottom). An action with no binding on the device shows
`(unbound)`; braces that name nothing are left as written, and `{{` writes a plain `{`. A line with a button picture
is a little taller.

    ui_show {id: "door", anchor: "bottom", offset: [0, -200], text: "{interact} Open the door", background: "#000000a0"}
    ui_toast {text: "Press {fly} to fly"}

`prompt_text {text}` returns the text as the player reads it (`Press [Cross]`), so an agent can check it without a
screenshot. The style follows the device unless the `prompts` option fixes it (see [INPUT.md](INPUT.md#button-prompts)).

## Tools

```
ui_show   {id: "health", kind: "bar", anchor: "bottom_left", offset: [40, -60], size: [320, 22],
           text: "Health", value: 80, max: 100, color: "#d03030"}
ui_update {id: "health", value: 65}
ui_toast  {text: "Checkpoint reached", seconds: 3}
ui_notify {title: "Garage keycard", text: "Opens the back door", icon: "bag", color: "#b8f07a"}
ui_list   {}
ui_remove {id: "health"}          # or {all: true}
```

`ui_show` creates or replaces a widget; `ui_update` changes only the fields you pass. Toasts stack up from the
bottom centre and fade by themselves; notices stack in a feed at the left edge (five at most).

## Scripts

    ui_text(id, text)                  show or change a line of text
    ui_bar(id, label, value, max)      show or change a bar
    ui_remove(id)
    ui_toast(text, seconds)
    ui_notify(title, text, icon)       a notice in the feed at the left edge ("" for no icon)
    ui_prompt(id, action, text)        a button prompt at the bottom centre: ui_prompt("door", "interact", "Open")
    action_label(name)                 "E", "A", "Cross"... for the device in use
    input_device()                     "keyboard", "xbox", "playstation" or "nintendo"

A script creates a widget with the defaults the first time it names it; style it once with `ui_show` (or keep
calling the function, which only changes the text or value). Requests are carried out after the scripts run each
frame. Example, a stamina bar that drains while running:

    fn update(dt) {
        let s = get_data(ID, "stamina");
        if type_of(s) != "f64" { s = 100.0; }
        s = if action_down("run") { s - dt * 20.0 } else { s + dt * 10.0 };
        s = if s < 0.0 { 0.0 } else if s > 100.0 { 100.0 } else { s };
        set_data(ID, "stamina", s);
        ui_bar("stamina", "Stamina", s, 100.0);
    }

## Not yet

Widgets are not saved with save games or scenes (a game's scripts rebuild them), there are no pictures from files and no buttons
yet, and the player cannot click them. See [AUDIT.md](AUDIT.md), item 8.
