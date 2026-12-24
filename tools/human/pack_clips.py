#!/usr/bin/env python3
"""Pack Quaternius' Universal Animation Library (1 and 2 Standard, CC0) into assets/human/clips.bin.

    python3 tools/human/pack_clips.py ual.npz assets/human/clips.bin

The source .npz holds `names`, `parent`, `rest_t`, `rest_q` (xyzw), and per clip `q__<clip>` and `t__<clip>` (local
rotations and translations, 30 frames a second) and `root__<clip>` (the root's true travel). Here every bone's
rotation becomes the turn from the library's rest pose in model space, written relative to its parent's turn. On a
skeleton whose bones are not turned at rest those are simply its local rotations, whatever its proportions.

File: "AHC1", u32 length of a JSON header, the header, then the tracks it points at (little endian).
Rotations: 6 bytes, the smallest three components at 15 bits and which one was left out (src/charstudio/human/clips.rs
`unpack`). Fingers that do not move cost one key. Pelvis: 3 x i16, leg lengths / 8192.
"""
import json
import struct
import sys

import numpy as np

# contract name -> library clip (docs/CHARACTER_STUDIO.md, "Clips")
CLIPS = {
    "idle": "Idle_Loop", "idle_fold_arms": "Idle_FoldArms_Loop", "idle_talk": "Idle_Talking_Loop", "idle_phone": "Idle_TalkingPhone_Loop",
    "idle_rail": "Idle_Rail_Loop", "idle_rail_call": "Idle_Rail_Call", "idle_no": "Idle_No_Loop", "yes": "Yes", "idle_lantern": "Idle_Lantern_Loop", "idle_torch": "Idle_Torch_Loop",
    "walk": "Walk_Loop", "walk_formal": "Walk_Formal_Loop", "walk_carry": "Walk_Carry_Loop", "run": "Jog_Fwd_Loop", "sprint": "Sprint_Loop",
    "crouch_idle": "Crouch_Idle_Loop", "crouch_walk": "Crouch_Fwd_Loop", "jump": "Jump_Start", "fall": "Jump_Loop", "land": "Jump_Land",
    "swim": "Swim_Fwd_Loop", "swim_idle": "Swim_Idle_Loop", "roll": "Roll", "climb_up": "ClimbUp_1m", "slide_start": "Slide_Start", "slide": "Slide_Loop", "slide_exit": "Slide_Exit",
    "sit_enter": "Sitting_Enter", "sit_idle": "Sitting_Idle_Loop", "sit_talk": "Sitting_Talking_Loop", "sit_exit": "Sitting_Exit", "drive": "Driving_Loop",
    "interact": "Interact", "pickup": "PickUp_Table", "consume": "Consume", "fix_kneel": "Fixing_Kneeling", "push": "Push_Loop", "dance": "Dance_Loop", "throw": "OverhandThrow", "open_chest": "Chest_Open",
    "farm_harvest": "Farm_Harvest", "farm_plant": "Farm_PlantSeed", "farm_water": "Farm_Watering", "chop_tree": "TreeChopping_Loop",
    "death": "Death01", "hit_chest": "Hit_Chest", "hit_head": "Hit_Head", "knockback": "Hit_Knockback", "get_up": "LayToIdle",
    "punch_jab": "Punch_Jab", "punch_cross": "Punch_Cross", "punch_hook": "Melee_Hook",
    "aim": "Pistol_Aim_Neutral", "aim_up": "Pistol_Aim_Up", "aim_down": "Pistol_Aim_Down", "pistol_idle": "Pistol_Idle_Loop", "pistol_shoot": "Pistol_Shoot", "pistol_reload": "Pistol_Reload",
    "sword_idle": "Sword_Idle", "sword_attack": "Sword_Attack", "sword_block": "Sword_Block", "sword_a": "Sword_Regular_A", "sword_b": "Sword_Regular_B", "sword_c": "Sword_Regular_C",
    "shield_idle": "Idle_Shield_Loop", "shield_block": "Shield_OneShot",
    "zombie_idle": "Zombie_Idle_Loop", "zombie_walk": "Zombie_Walk_Fwd_Loop", "zombie_attack": "Zombie_Scratch",
}
LOOPS = {"idle_rail_call", "yes", "sword_idle", "aim", "aim_up", "aim_down"}
FPS = 30


def mul(a, b):
    ax, ay, az, aw = np.moveaxis(a, -1, 0)
    bx, by, bz, bw = np.moveaxis(b, -1, 0)
    return np.stack([aw * bx + ax * bw + ay * bz - az * by, aw * by - ax * bz + ay * bw + az * bx, aw * bz + ax * by - ay * bx + az * bw, aw * bw - ax * bx - ay * by - az * bz], -1)


def inv(q):
    return q * np.array([-1.0, -1.0, -1.0, 1.0])


def rot(q, v):
    u, w = q[..., :3], q[..., 3:]
    t = 2 * np.cross(u, v)
    return v + w * t + np.cross(u, t)


def fk(parent, q, t):
    wq, wt = np.zeros_like(q), np.zeros(q.shape[:-1] + (3,))
    for i, p in enumerate(parent):
        if p < 0:
            wq[..., i, :], wt[..., i, :] = q[..., i, :], t[..., i, :]
        else:
            wq[..., i, :] = mul(wq[..., p, :], q[..., i, :])
            wt[..., i, :] = wt[..., p, :] + rot(wq[..., p, :], t[..., i, :])
    return wq, wt


def pack_quat(q):
    """(n, 4) xyzw -> n * 6 bytes"""
    q = q / np.linalg.norm(q, axis=-1, keepdims=True)
    big = np.abs(q).argmax(-1)
    q = q * np.sign(q[np.arange(len(q)), big])[:, None]
    out = bytearray()
    for v, b in zip(q, big):
        k = [int(round((np.delete(v, b)[i] * np.sqrt(2) * 0.5 + 0.5) * 32767)) for i in range(3)]
        k = [min(max(x, 0), 32767) for x in k]
        x = k[0] | k[1] << 15 | k[2] << 30 | int(b) << 45
        out += struct.pack("<Q", x)[:6]
    return bytes(out)


def spans(on, loop):
    """Runs of True as [first, last] frames (a run across the end of a loop goes past the last frame)."""
    n = len(on) - 1 if loop else len(on)
    on = np.array(on[:n])
    if on.all():
        return [[0, n]] if loop else [[0, n - 1]]
    if not on.any():
        return []
    # (a gap of a frame or two is the weight passing from heel to toe)
    for g in (1, 2):
        for s in range(n):
            e = s + g + 1
            if (loop or e < n) and on[s] and on[e % n]:
                for k in range(s + 1, e):
                    on[k % n] = True
    out = []
    for s in range(n):
        if on[s] and (not on[s - 1] if (loop or s > 0) else True):
            e = s
            while (loop or e + 1 < n) and on[(e + 1) % n]:
                e += 1
            if e - s >= 1:
                out.append([s, e])
    return out


def main(src, dst):
    d = np.load(src, allow_pickle=True)
    names = [str(x) for x in d["names"]]
    parent = [int(x) for x in d["parent"]]
    ix = {n: i for i, n in enumerate(names)}
    rq, rt = fk(parent, d["rest_q"].astype(float), d["rest_t"].astype(float))
    keep = [i for i, n in enumerate(names) if n != "root" and "leaf" not in n]
    new = {i: k for k, i in enumerate(keep)}
    leg = float(np.linalg.norm(rt[ix["calf_l"]] - rt[ix["thigh_l"]]) + np.linalg.norm(rt[ix["foot_l"]] - rt[ix["calf_l"]]))
    blob = bytearray()
    clips = []
    for name, lib in CLIPS.items():
        loop = "_Loop" in lib or name in LOOPS
        q, t = d["q__" + lib].astype(float), d["t__" + lib].astype(float)
        travel = d["root__" + lib].astype(float)[:, :3]
        n = len(q)
        wq, wt = fk(parent, q, t)
        delta = mul(wq, np.broadcast_to(inv(rq), wq.shape))
        local = np.zeros((n, len(keep), 4))
        for k, i in enumerate(keep):
            p = parent[i]
            local[:, k] = delta[:, i] if p not in new else mul(inv(delta[:, p]), delta[:, i])
            for f in range(1, n):
                if np.dot(local[f, k], local[f - 1, k]) < 0:
                    local[f, k] *= -1
            if loop:  # close the loop exactly: spread the gap between the ends over the clip
                a, b = local[0, k], local[-1, k] * (1 if np.dot(local[0, k], local[-1, k]) >= 0 else -1)
                local[-1, k] = b
                if np.abs(a - b).max() < 0.05:
                    sgn = 1 if np.dot(local[0, k], local[-2, k]) >= 0 else -1
                    local[:, k] += np.linspace(0, 1, n)[:, None] * (a * sgn - local[-1, k])
        pel = wt[:, ix["pelvis"]] - rt[ix["pelvis"]]
        if loop and np.abs(pel[-1] - pel[0]).max() < 0.05:
            pel += np.linspace(0, 1, n)[:, None] * (pel[0] - pel[-1])
        # contacts: the lowest of heel, ball and toe is on the ground and does not slide
        speed = float(np.hypot(*(travel[-1] - travel[0])[[0, 2]])) / ((n - 1) / FPS)
        contacts = []
        for s in "lr":
            fo, ba = ix["foot_" + s], ix["ball_" + s]
            pts = np.stack([
                wt[:, fo] + rot(delta[:, fo], np.array([0, -rt[fo, 1], -0.05])),
                wt[:, ba] + rot(delta[:, fo], np.array([0, -rt[ba, 1], 0])),
                wt[:, ba] + rot(delta[:, ba], np.array([0, -rt[ba, 1], 0.08])),
            ], 1) + (travel - travel[0])[:, None]
            low = pts[:, :, 1].argmin(1)
            y = pts[np.arange(n), low, 1] - travel[:, 1]
            slip = np.zeros(n)
            for f in range(n):
                g, h = (f, f + 1) if f + 1 < n else (f - 1, f)
                slip[f] = np.hypot(*(pts[h, low[f]] - pts[g, low[f]])[[0, 2]]) * FPS
            contacts.append(spans((y < 0.03) & (slip < 0.3 * speed + 0.3), loop))
        at = len(blob)
        flags = bytearray()
        tracks = bytearray()
        for k in range(len(keep)):
            x = local[:, k]
            c = np.clip(np.abs(x @ (x[0] / np.linalg.norm(x[0]))) / np.linalg.norm(x, axis=1), -1, 1)
            if 2 * np.degrees(np.arccos(c)).max() < 0.4:
                flags.append(0)
                tracks += pack_quat(x[:1])
            else:
                flags.append(1)
                tracks += pack_quat(x)
        blob += flags + tracks
        p16 = np.clip(np.round(pel / leg * 8192), -32768, 32767).astype("<i2")
        blob += p16.tobytes()
        go = (travel[-1] - travel[0]) / leg
        clips.append({"name": name, "source": lib, "frames": n, "loop": loop, "travel": [round(float(x), 4) for x in go], "contacts": contacts, "at": at})
        print(f"{name:16} {n:4} frames {'loop' if loop else '    '} speed {speed:5.2f} m/s contacts {contacts}  {(len(blob) - at) / 1024:.1f} KB")
    head = {
        "fps": FPS, "leg": round(leg, 5), "license": "CC0 1.0, Quaternius, Universal Animation Library 1 and 2 (Standard)",
        "bones": [{"name": names[i].lower(), "parent": new.get(parent[i], -1), "rest": [round(float(x), 5) for x in rt[i]]} for i in keep],
        "tips": {names[i].lower().replace("_leaf", "").replace("04", "03"): [round(float(x), 5) for x in rt[i]] for i in range(len(names)) if "04_leaf" in names[i]},
        "clips": clips,
    }
    js = json.dumps(head, separators=(",", ":")).encode()
    with open(dst, "wb") as f:
        f.write(b"AHC1" + struct.pack("<I", len(js)) + js + bytes(blob))
    print(f"{len(clips)} clips, {len(keep)} bones, {(8 + len(js) + len(blob)) / 1024:.0f} KB")


if __name__ == "__main__":
    main(*sys.argv[1:3])
