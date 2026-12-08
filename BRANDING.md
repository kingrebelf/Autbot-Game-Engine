# Autbot branding

Autbot Engine is free to use, and its source is open. In return, games made with it keep the engine's
branding: that is a condition of the [licence](LICENSE) (MIT plus a splash screen clause). This page says what
that means in practice. To ship a game without the splash, ask for written permission.

![The Autbot splash screen](assets/branding/autbot_splash.png)

## What every game shows

Every windowed game built on Autbot Engine opens with the **"Made with Autbot" splash**: the planet rises out of
black, the Autbot logo fades in, holds, and fades out into the game. It lasts at least four and a half seconds.
The world loads while it plays, and the logo stays up, with a progress bar under it, until the world is really
ready: the start scene's towns are built, the vegetation in view has streamed in and frames are steady (at most
two minutes). After the logo has fully appeared and the world is ready, a key or a click skips to the fade-out.

The splash is compiled into the executable (`src/splash.rs`, images in `assets/branding/`). A game needs no
files for it and has nothing to set up.

Tools that do not open a game window (`autbot shot`, `bench`, `headless`, `mcp`, `call`) do not show it.

## What you may do

- Show your own logos and splash screens **after** the Autbot splash.
- Give your game its own name, window title, window icon and executable icon.
- Say "Made with Autbot Engine" anywhere you like, and use the logo to do so, unchanged.

## What you may not do

- Remove, shorten, hide, recolour, cover or replace the Autbot splash, or show it after your own.
- Change the Autbot logo, or use it in a way that suggests Autbot made or endorses your game.
- Call a modified version of the engine "Autbot", or use the Autbot name or logo as the name or logo of
  your own engine, tool or fork. Forks are welcome under their own name.

## Files

| File | What it is |
| --- | --- |
| `assets/branding/autbot_splash.png` | The splash screen, 1920x1080 |
| `assets/branding/autbot_splash_animated.mp4` | The splash as a video: the reference for the animation |
| `assets/branding/autbot_logo.png` | The logo on its own, 1920x1080 |
| `assets/branding/autbot_icon.png`, `autbot.ico` | The green Autbot mark: window and executable icon |
| `assets/branding/splash_background.jpg`, `splash_logo.png` | The two layers the engine animates (made by `tools/make_splash_assets.py`) |

The Autbot name and logo are trademarks of the Autbot Engine project. They are not licensed for any other use
by the engine's software licence.
