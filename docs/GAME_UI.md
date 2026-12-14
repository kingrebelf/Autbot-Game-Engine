# Game UI

A game made with Autbot can put its own text, panels, bars and short messages ("toasts") on screen. Agents do it
with tools, scripts with a few functions. Widgets are drawn under the engine's own HUD (FPS, minimap, console)
and they appear in screenshots, so an agent can check its interface by looking.

## Widgets

Every widget has an `id` you choose (letters, digits, `_`, `-`, `.`; up to 64) and these fields:

| field | default | meaning |
|---|---|---|
| `kind` | `text` | `text`, `panel` (a filled box) or `bar` (a box filled to `value / max`, with its `text` as a label) |
| `anchor` | `top_left` | `top_left`, `top`, `top_right`, `left`, `center`, `right`, `bottom_left`, `bottom`, `bottom_right` |
| `offset` | `[20, 20]` | pixels from the anchor on a 1080p screen, `+x` right and `+y` down; scaled with the window |
| `size` | `[300, 24]` | width and height of a bar, or the smallest size of a panel, at 1080p (a panel grows to fit its text; text sizes itself) |
| `text` | `""` | up to 2000 characters; `\n` starts a new line |
| `color` | `#ffffff` | `#rgb`, `#rrggbb` or `#rrggbbaa`; the text colour, or the fill of a bar (a bar's label is white) |
| `background` | none | a box behind the widget: a panel's fill, or a bar's track (dark by default) |
| `scale` | `1` | text size, 0.25 to 8 |
| `value`, `max` | `0`, `1` | how full a bar is |
| `visible` | `true` | hide without removing |
| `seconds` | `0` | removes itself after this many seconds; 0 stays |
| `layer` | `0` | higher layers draw on top |

At most 512 widgets. Wrong fields are refused with a "did you mean".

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
ui_list   {}
ui_remove {id: "health"}          # or {all: true}
```

`ui_show` creates or replaces a widget; `ui_update` changes only the fields you pass. Toasts stack up from the
bottom centre and fade by themselves.

## Scripts

    ui_text(id, text)                  show or change a line of text
    ui_bar(id, label, value, max)      show or change a bar
    ui_remove(id)
    ui_toast(text, seconds)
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

Widgets are not saved with save games or scenes (a game's scripts rebuild them), there are no images or buttons
yet, and the player cannot click them. See [AUDIT.md](AUDIT.md), item 8.
