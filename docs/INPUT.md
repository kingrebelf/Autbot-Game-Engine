# Controls, rebinding and gamepads

Everything the player does is a named **action** (`forward`, `jump`, `primary`, `quicksave`...). Keys, mouse
buttons and gamepad controls are **bound** to actions, and any of them can be changed. Games add their own
actions (`interact`, `reload`, `open_map`...) and read them from scripts; agents can hold them in play-tests.

## Default bindings

| Action | Keyboard and mouse | Gamepad |
| --- | --- | --- |
| forward / back / left / right | `W` `S` `A` `D`, arrow keys | left stick |
| look | mouse | right stick |
| run (sprint in third person) | `Shift` | `LB` / L1 |
| sprint (third person; run in first person) | | left stick press (`LS` / L3) |
| walk (third person, hold) | `Alt` | |
| jump (swim up, fly up) | `Space` | `A` / Cross |
| crouch (dive, fly down) | `Ctrl`, `C` | `B` / Circle |
| primary (swing the axe) | left mouse button | `RT` / R2 |
| aim (third person, hold) | right mouse button | `LT` / L2 |
| toggle_view (first / third person) | `Tab` | right stick press (`RS` / R3) |
| shoulder_swap (third person) | `Q` | d-pad right |
| fly | `F` | `Y` / Triangle |
| noclip | `N` | |
| minimap | `M` | `View` / Create |
| menu | `Esc` (always) | `Menu` / Options |
| console | `` ` ``, `T` | |
| help | `F1`, `H` | |
| screenshot / hud | `F2` / `F3` | |
| quicksave / quickload | `F5` / `F9` | |
| fullscreen | `F11` | |
| vehicle (get in or out, see [VEHICLES.md](VEHICLES.md)) | `V` | d-pad up |
| vehicle_reset (repair the car you drive) | `R` | |
| skip_cutscene (see [CINEMATICS.md](CINEMATICS.md)) | `Enter`, `Esc` (always) | `B` / Circle |

The third-person actions (`sprint`, `walk`, `aim`, `toggle_view`, `shoulder_swap`) are explained in
[CHARACTER.md](CHARACTER.md).

In the menu the gamepad's d-pad (or left stick) moves and changes values, `A` / Cross chooses, `B` / Circle or `Menu` / Options
closes. The triggers are analog: `action_value("primary")` gives how far `RT` / R2 is pulled.

## Xbox, PlayStation and other pads

Pads work natively, with no Steam or DS4Windows in between, and are found when they are plugged in or paired:

| Pad | Windows | Linux | macOS |
| --- | --- | --- | --- |
| Xbox One / Series, Xbox 360 | yes (Windows.Gaming.Input) | yes | yes |
| PlayStation 5 DualSense, DualSense Edge | yes (USB and Bluetooth) | yes | yes |
| PlayStation 4 DualShock 4 | yes | yes | yes |
| Switch Pro, 8BitDo, Logitech and most others | yes, through the controller database | yes | yes |

Buttons are named by **position**: `pad:south` is the bottom face button, which is `A` on an Xbox pad, Cross on a
PlayStation pad and `B` on a Nintendo pad. So one binding works on every pad, and the button prompts show the right
symbol for the pad in hand. The engine knows which kind of pad it is from its USB vendor (Sony, Microsoft,
Nintendo) or its name; other makes use Xbox names.

The engine ships the SDL controller database (hundreds of pads). A pad it still does not know can be taught with a
`gamecontrollerdb.txt` (SDL format, for example from
[SDL_GameControllerDB](https://github.com/mdqinc/SDL_GameControllerDB)) next to the engine or in the folder it runs
in; the `SDL_GAMECONTROLLERCONFIG` variable works too.

In the console:

    pads        the connected pads, their kind, and where their buttons come from (driver, sdl or none)
    padtest     prints every button and stick movement, to check a pad (padtest again stops)

`get_bindings` lists the same under `gamepad_details`. On Linux the engine needs libudev (`sudo apt install
libudev-dev` to build).

## Button prompts

The engine follows the device the player used last: a key, a click or a real push of the mouse switches to
keyboard prompts; a button or a stick pushed past halfway switches to that pad's prompts. Every prompt on screen
changes at once: the controls screen (F1), the pause menu's hints and the game's own UI.

Game UI text holds tokens that become button pictures (see [GAME_UI.md](GAME_UI.md#button-prompts)):

    ui_show {id: "door", anchor: "bottom", offset: [0, -200], text: "{interact} Open the door", background: "#000000a0"}

shows `E` on a key cap, a pink square on a DualSense, a blue `X` on an Xbox pad. `{move}` and `{look}` show WASD and
the mouse, or the sticks.

To always show one style (for a game made for one console, or to check the look without a pad), set
`prompts` to `keyboard`, `xbox`, `playstation` or `nintendo` (`auto` follows the device):

    prompts playstation                       console
    set_bindings {prompts: "playstation"}     tool

Agents read the text a player sees with `prompt_text {text: "Press {jump}", style: "playstation"}` (gives
`Press [Cross]`), and `get_bindings` gives each action's `prompt`, the `device` in use and the `prompt_style`.
An `input_device` event is raised when the player switches. Scripts have `action_label(name)`, `input_device()` and
`ui_prompt(id, action, text)`.

## Rumble

The controller shakes for what the player would feel: hard landings (not ordinary jumps), hits, their own shots,
crashes of the vehicle they drive, explosions and falling trees nearby. Games add their own moments:

    rumble {low: 0.8, high: 0.3, seconds: 0.4}      tool: the heavy and the light motor, 0 to 1
    rumble(0.5, 0.2)                                script: strength, seconds

**Controller rumble** in the Esc menu (`rumble`, 0 to 1) scales all of it, 0 turns it off. Only the pad used last
shakes, and nothing does while the window is in the background. A pad or a system without rumble simply stays still:
the tool returns `{supported}`. (gilrs drives it: XInput or Windows.Gaming.Input pads on Windows, evdev on Linux. Not
on macOS, and some PlayStation pads on Windows may stay still.)

## Binding names

| Binding | Meaning |
| --- | --- |
| `key:w`, `key:space`, `key:shiftleft`, `key:f5`, `key:1`, `key:arrowup` | a key, by its position on a US keyboard (so `key:w` stays where it is on AZERTY) |
| `mouse:left`, `mouse:right`, `mouse:middle`, `mouse:back`, `mouse:forward` | a mouse button |
| `pad:south` (`a`), `pad:east` (`b`), `pad:west` (`x`), `pad:north` (`y`), `pad:lb`, `pad:rb`, `pad:lt`, `pad:rt`, `pad:select`, `pad:start`, `pad:lstick`, `pad:rstick`, `pad:up`, `pad:down`, `pad:left`, `pad:right` | a gamepad button (Xbox and PlayStation names work too: `pad:cross`, `pad:r2`) |
| `pad:lx+`, `pad:lx-`, `pad:ly+`, `pad:ly-`, `pad:rx+`, `pad:rx-`, `pad:ry+`, `pad:ry-` | one direction of a stick; `y+` is up |

Short forms are accepted and stored in full: `w` is `key:keyw`, `shift` is `key:shiftleft`, `1` is `key:digit1`.

## Rebinding as a player

`Esc`, then **Key bindings**, lists every action with its keys and mouse buttons on the left and its controller
buttons on the right, the game's own actions at the end. It works with the mouse, the keyboard and a controller:

| | Keyboard | Controller |
| --- | --- | --- |
| change (then press the new control) | `Enter`, or click | `A` / Cross |
| clear | `Delete` | `X` / Square |
| back to the default | `R`, or click Reset | `Y` / Triangle |
| leave | `Esc` | `B` / Circle |

The new control takes the place of the first one the action had on that device; a second key stays. If another action
already answers to it the screen asks: **Replace** takes it from the other action, **Keep both** lets it do both, and
Cancel changes nothing. Actions that never listen at the same time (on foot and in a vehicle, a cutscene) may share a
control without a question. A small warning sign marks controls that do two things at once. Listening ends after eight
seconds or with `Esc`, which cannot be bound; `F1` cannot either (it opens Autbot Studio). The camera stick is changed
with `set_bindings`.

![The key bindings screen asking what to do with a key that is already in use](images/key_bindings.jpg)

Or in the console (`` ` ``):

    bindings                          list every action and its bindings
    bind jump key:space pad:a         bind an action (replaces its bindings)
    unbind noclip                     no bindings
    resetbinds [action]               back to the defaults (one action, or all)
    sensitivity 1.5                   mouse look speed
    invert                            invert vertical look on/off
    prompts auto|keyboard|xbox|playstation|nintendo   button prompt style

Changes are saved in `autbot_settings.json` under `input`, which only stores what differs from the defaults. What a
player changed for a game's own actions is saved too, and applies as soon as the game defines them.
`Esc` always opens the menu whatever is bound, so you can never lock yourself out (while a cutscene plays, Esc skips it first).

## Games and agents

| Tool | What it does |
| --- | --- |
| `get_bindings` | every action, its bindings and defaults, whether it is held, its prompt, look options, gamepads and their kind, the device in use |
| `set_bindings {bindings: {action: [..]}, mouse_sensitivity, invert_y, pad_look_speed, deadzone, prompts, reset, save}` | rebind; checked as a whole, so one bad name changes nothing; `save: true` writes the player's file |
| `define_action {name, bindings, doc}` | add a game action |
| `prompt_text {text, style?}` | the text with its `{action}` tokens as the player sees them |
| `set_input {actions: [..]}` | hold actions (alongside `forward`, `run`, `jump`...); press-once actions such as `quicksave` run once when they start being held |

A game action raises an `action` event `{action, pressed}` when it is pressed and released (built-in actions do
not, to keep the event stream quiet). Scripts read any action every frame:

    fn update(dt) {
        if action_down("interact") && distance_to_player(ID) < 3.0 {
            emit("opened", ID);
        }
    }

`action_value(name)` gives 0 to 1, so a stick pushed halfway gives 0.5.
