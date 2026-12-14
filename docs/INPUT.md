# Controls, rebinding and gamepads

Everything the player does is a named **action** (`forward`, `jump`, `primary`, `quicksave`...). Keys, mouse
buttons and gamepad controls are **bound** to actions, and any of them can be changed. Games add their own
actions (`interact`, `reload`, `open_map`...) and read them from scripts; agents can hold them in play-tests.

## Default bindings

| Action | Keyboard and mouse | Gamepad |
| --- | --- | --- |
| forward / back / left / right | `W` `S` `A` `D`, arrow keys | left stick |
| look | mouse | right stick |
| run | `Shift` | left stick press, `LB` |
| jump (swim up, fly up) | `Space` | `A` / Cross |
| crouch (dive, fly down) | `Ctrl`, `C` | `B` / Circle |
| primary (swing the axe) | left mouse button | `RT` / R2 |
| fly | `F` | `Y` / Triangle |
| noclip | `N` | |
| minimap | `M` | `Back` / Share |
| menu | `Esc` (always) | `Start` / Options |
| console | `` ` ``, `T` | |
| help | `F1`, `H` | |
| screenshot / hud | `F2` / `F3` | |
| quicksave / quickload | `F5` / `F9` | |
| fullscreen | `F11` | |
| vehicle (get in or out, see [VEHICLES.md](VEHICLES.md)) | `V` | d-pad up |
| vehicle_reset (repair the car you drive) | `R` | |

In the menu the gamepad's d-pad moves and changes values, `A` chooses, `B` or `Start` closes.
Gamepads are found when they are plugged in; `get_bindings` lists the connected ones. On Linux the engine needs
libudev (`sudo apt install libudev-dev` to build).

## Binding names

| Binding | Meaning |
| --- | --- |
| `key:w`, `key:space`, `key:shiftleft`, `key:f5`, `key:1`, `key:arrowup` | a key, by its position on a US keyboard (so `key:w` stays where it is on AZERTY) |
| `mouse:left`, `mouse:right`, `mouse:middle`, `mouse:back`, `mouse:forward` | a mouse button |
| `pad:south` (`a`), `pad:east` (`b`), `pad:west` (`x`), `pad:north` (`y`), `pad:lb`, `pad:rb`, `pad:lt`, `pad:rt`, `pad:select`, `pad:start`, `pad:lstick`, `pad:rstick`, `pad:up`, `pad:down`, `pad:left`, `pad:right` | a gamepad button (Xbox and PlayStation names work too: `pad:cross`, `pad:r2`) |
| `pad:lx+`, `pad:lx-`, `pad:ly+`, `pad:ly-`, `pad:rx+`, `pad:rx-`, `pad:ry+`, `pad:ry-` | one direction of a stick; `y+` is up |

Short forms are accepted and stored in full: `w` is `key:keyw`, `shift` is `key:shiftleft`, `1` is `key:digit1`.

## Rebinding as a player

In the console (`` ` ``):

    bindings                          list every action and its bindings
    bind jump key:space pad:a         bind an action (replaces its bindings)
    unbind noclip                     no bindings
    resetbinds [action]               back to the defaults (one action, or all)
    sensitivity 1.5                   mouse look speed
    invert                            invert vertical look on/off

Changes are saved in `autbot_settings.json` under `input`, which only stores what differs from the defaults.
`Esc` always opens the menu whatever is bound, so you can never lock yourself out.

## Games and agents

| Tool | What it does |
| --- | --- |
| `get_bindings` | every action, its bindings and defaults, whether it is held, look options, gamepads |
| `set_bindings {bindings: {action: [..]}, mouse_sensitivity, invert_y, pad_look_speed, deadzone, reset, save}` | rebind; checked as a whole, so one bad name changes nothing; `save: true` writes the player's file |
| `define_action {name, bindings, doc}` | add a game action |
| `set_input {actions: [..]}` | hold actions (alongside `forward`, `run`, `jump`...); press-once actions such as `quicksave` run once when they start being held |

A game action raises an `action` event `{action, pressed}` when it is pressed and released (built-in actions do
not, to keep the event stream quiet). Scripts read any action every frame:

    fn update(dt) {
        if action_down("interact") && distance_to_player(ID) < 3.0 {
            emit("opened", ID);
        }
    }

`action_value(name)` gives 0 to 1, so a stick pushed halfway gives 0.5.
