"""Palette definitions for the lowpoly, toon and toy styles.

Every palette has the same 32 ramps x 8 steps in the same grid cells, so a model that is UV-mapped once can be
re-skinned by swapping the texture. Edit the hex values here and run build_palettes.py to regenerate everything.
"""

# Left half of the sheet (columns 0-7), then right half (columns 8-15); one ramp per row.
RAMPS = [
    "grass", "leaf", "pine", "moss", "dirt", "sand", "rock_warm", "rock_cool",
    "water", "snow", "wood_light", "wood_mid", "wood_dark", "plaster", "brick", "concrete",
    "red", "orange", "yellow", "lime", "green", "teal", "sky", "blue",
    "purple", "pink", "leather", "grey", "steel", "gold", "copper", "glow",
]
STEPS = ["ink", "deep", "shade", "dim", "base", "light", "bright", "pale"]
# The glow row is not a ramp: eight separate light colours.
GLOWS = ["red", "orange", "yellow", "green", "cyan", "blue", "violet", "white"]
METALS = ("steel", "gold", "copper")


def _b(text):
    return dict(zip(RAMPS[:-1], text.split()))


BASE = {
    "lowpoly": _b("7DB249 4F9A46 2F6E57 8C9440 8A5F41 E3C68C A3927F 7C8A99 3E9CC4 DCE9F2 D2A468 A8713F 6B432B EADCC2 "
                  "B5553F B3B1A8 D2453B E8843A F2C544 B4CF4B 3FA564 2FA39B 78C3E6 3C6FC1 7D56B0 E37FA3 7C4A2D 8E8E8E "
                  "9AA6B2 DBA63A C4734A"),
    "toon": _b("6CCB3F 35B24A 1F8463 A1AB33 A0643A FFD98A B79C86 8296B8 27A9E8 E6F3FF EBB264 C67C3B 84482C FFEBCB "
               "D25A45 BDBCC4 EE3B3B FF8A2A FFD22E B8E335 1FB968 16B8B0 6FD0FF 2F6CF0 8A4FE0 FF7BB5 95522E 9795A0 "
               "A3B4CC FFBC2E E07F4C"),
    "toy": _b("5DB85A 3E9B3A 1E7A58 9AA544 7A5648 F2D59B B9A48F 7F97B2 2F9BD8 F4F4EE E6BC80 C98F52 965A2A F6EAD2 "
              "C8563E BFC1C0 E0312B F57C1F FBC91B A6CE39 0C9E5C 12A5A0 63BDEB 1A62C6 7B4BB3 F58BB0 A2583C 8F8F8F "
              "A9B6C2 E3B04B C97F58"),
}
GLOW = {
    "lowpoly": "FF5340 FF9A3C FFD862 7DF07A 62E8F5 5AA0FF B57CFF FFF4DC".split(),
    "toon": "FF3B4E FF8E1F FFE03A 5CFF5C 3DF2FF 3F8CFF B94DFF FFFBEA".split(),
    "toy": "FF4A3D FF9430 FFDA4A 6FE86A 5FE3EE 4F9BFF B070F5 FFF6E0".split(),
}

# How each style builds a ramp out from its base colour (OKLCH).
#   ink/dark: lightness of steps 0 and 1 as a share of the base; top: how far step 7 goes towards white
#   cool/warm: degrees the shadows lean to blue-violet and the lights to yellow; cs/cl: chroma at the dark and light end
SHAPE = {
    "lowpoly": dict(ink=0.40, dark=0.54, top=0.70, cool=26, warm=16, cs=0.80, cl=0.42),
    "toon": dict(ink=0.30, dark=0.52, top=0.80, cool=40, warm=20, cs=1.00, cl=0.40),
    "toy": dict(ink=0.46, dark=0.60, top=0.72, cool=12, warm=8, cs=0.95, cl=0.38),
}

# Themes: `set` replaces base colours, `tint` = (hex, amount) mixes every ramp towards a light colour,
# `sat` and `light` scale chroma and lightness, `rough` is the theme's own default roughness (own ORM sheet). The first theme of each style is its master.
THEMES = {
    "lowpoly": {
        "summer": {},
        "autumn": dict(sat=0.96, tint=("F0B070", 0.06), set=dict(
            grass="A8963A", leaf="DE6F2A", pine="4C6B45", moss="A8842F", dirt="80604F", water="4A8FA6", lime="C9B23F")),
        "winter": dict(sat=0.82, tint=("BFD4EE", 0.10), set=dict(
            grass="CFE0EA", leaf="7DAAA0", pine="3F6F72", moss="A9A878", dirt="857468", sand="D9C3A0", water="5FA3D6",
            snow="EEF5FB")),
        "desert": dict(tint=("F5C48A", 0.08), set=dict(
            grass="DDB873", leaf="8FA04B", pine="5F7F4E", moss="A79A4A", dirt="B8643C", sand="F6D9A0",
            rock_warm="C4835A", rock_cool="A58B80", water="35AFAE", snow="F8F2E8", plaster="EFCFA8")),
        "night": dict(sat=1.0, light=0.84, tint=("3B4F9A", 0.18), set=dict(leaf="4F9A2E", rock_cool="6F86A6", leather="8A4A36")),
    },
    "toon": {
        "day": {},
        "sunset": dict(tint=("FF8A5C", 0.16), set=dict(water="6C7FE0", snow="FFEDEE", grass="C2B23A", leaf="7FA838", pine="3E7468", sky="FFA98F")),
        "moonlit": dict(sat=1.0, light=0.84, tint=("3A48C8", 0.18), set=dict(leaf="4BB22F", rock_cool="7590C4", dirt="96684E", leather="9A4A34")),
        "candy": dict(sat=0.92, tint=("FFC4EC", 0.10), set=dict(
            grass="7FE0B0", leaf="FF8FC4", pine="B07BE8", moss="F4D06A", dirt="A8654F", sand="FFE3B8", rock_warm="F2B5A7",
            rock_cool="A9A6F0", water="3FC3EE", snow="FFF3FB", wood_light="F7C98F", wood_mid="D98B6A", wood_dark="8E4B4B",
            plaster="FFF0DC", brick="F2707F", concrete="D9CDE6")),
        "spooky": dict(sat=0.88, light=0.90, set=dict(
            grass="6B8F4A", leaf="8A5BB0", pine="3C5A66", moss="9BB32E", dirt="5E4552", sand="B9A78C", rock_warm="85788A",
            rock_cool="646C93", water="4FC27A", snow="CFCFE6", sky="8F83B8", wood_light="A98A78", wood_mid="7A5A5E", wood_dark="4B3646",
            plaster="CFC6B8", brick="8C4458", concrete="8D8AA0")),
    },
    "toy": {
        "bright_plastic": {},
        "wooden_blocks": dict(rough=0.62, sat=0.90, tint=("E3BE8C", 0.14), set=dict(
            sand="F0CF94", wood_light="D9A45F", grey="8A857C", grass="8DB05A", leaf="5F8F45", pine="3C6650", moss="AFA63C", dirt="7C5744", rock_warm="CFAE84", rock_cool="8496A2",
            water="4E97B8", snow="FAF5EA", plaster="F3E0BC", brick="BF5230", concrete="C9BDA8", steel="B3B4B2")),
        "modelling_clay": dict(rough=0.80, sat=0.88, light=0.95, set=dict(
            grass="6E9E3F", leaf="3F7F3C", pine="2C5F50", red="BF3B34", orange="DE7B3A", yellow="E8B82E", blue="35599E",
            purple="7A4A97", snow="F2F2EE", plaster="E6CFA6", brick="A8442F", water="2F7FB4", wood_light="D9A765",
            steel="9FA9B2")),
        "pastel_nursery": dict(rough=0.42, sat=0.90, tint=("FFF1E6", 0.24), set=dict(
            grass="8FD6A2", leaf="F2A7B8", pine="55A894", water="45AEE6", dirt="A07C74", leather="B5654A", rock_warm="D9B8C4",
            rock_cool="8FA2D0", brick="B79AE0", red="F0706E", blue="5B94E0", purple="9C7AD0", pink="FF8FC0", wood_mid="D9A276",
            wood_dark="A67C5E", copper="C9744A")),
        "retro_tin": dict(rough=0.24, sat=0.92, tint=("E8D3A0", 0.10), set=dict(
            grass="8E9A32", leaf="4C7A3A", pine="1F5A50", moss="B09A2C", red="C23A2B", orange="DB7428", yellow="E5B12E",
            teal="2B8C86", sky="8DBFC4", blue="24508E", pink="DE8C86", water="2F8E9C", plaster="F0DDB0", snow="F6F1E4",
            brick="B02E24", dirt="6E4A3C", gold="C99A4E")),
    },
}

# Roughness and metalness written to the ORM sheet: (default, overrides).
SURFACE = {
    "lowpoly": (0.90, 0.0, dict(water=(0.25, 0.0), snow=(0.80, 0.0), steel=(0.50, 0.80), gold=(0.45, 0.80), copper=(0.50, 0.80))),
    "toon": (1.00, 0.0, dict(water=(0.60, 0.0), steel=(0.70, 0.0), gold=(0.65, 0.0), copper=(0.70, 0.0))),
    "toy": (0.32, 0.0, dict(
        water=(0.12, 0.0), snow=(0.40, 0.0), wood_light=(0.55, 0.0), wood_mid=(0.55, 0.0), wood_dark=(0.55, 0.0),
        sand=(0.75, 0.0), dirt=(0.70, 0.0), leather=(0.60, 0.0), rock_warm=(0.50, 0.0), rock_cool=(0.50, 0.0),
        concrete=(0.55, 0.0), brick=(0.45, 0.0), plaster=(0.45, 0.0), steel=(0.28, 0.85), gold=(0.28, 0.85),
        copper=(0.32, 0.85))),
}
