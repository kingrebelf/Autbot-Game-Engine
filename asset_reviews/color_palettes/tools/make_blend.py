"""Writes <style>/blend/Palettes_<style>.blend: one asset-marked material per theme plus the demo scene.

    python make_blend.py                          (bpy module, or blender -b -P make_blend.py)
"""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bpy

import blender_palette as bp
import demo_scene
from palette_data import THEMES

for style, themes in THEMES.items():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    ob = demo_scene.build(style)
    for theme in themes:
        mats = [bp.material(style, theme)]
        if style == "toon":
            mats += [bp.material(style, theme, pbr=True), bp.outline_material(style, theme)]
        for m in mats:
            m.use_fake_user = True
            m.asset_mark()
            m.asset_data.description = f"{style} palette, {theme.replace('_', ' ')} theme"
            m.asset_data.tags.new(style)
    master = next(iter(themes))
    if style == "toon":
        bp.add_outline(ob, style, master, 0.022)
    bp.reskin(ob, style, master)
    demo_scene.stage(style, master, False)
    bpy.context.scene.render.engine = "CYCLES"
    for img in bpy.data.images:  # self-contained file
        if img.source == "FILE":
            img.pack()
    out = bp.ROOT / style / "blend"
    out.mkdir(parents=True, exist_ok=True)
    bpy.ops.wm.save_as_mainfile(filepath=str(out / f"Palettes_{style}.blend"), compress=True)
