"""Append catalog expansion items to the Prop Library without touching the original queue.
usage: python gen_expansion.py <expansion_items.json from build_index.py> <Prop Library dir>
Numbers continue after the original catalog_queue.json. Existing folders are never deleted."""
import json, re, os, sys
items = json.load(open(sys.argv[1])); root = sys.argv[2]
orig = json.load(open(os.path.join(root, 'catalog_queue.json')))
start = max(i['queue'] for i in orig)
def clean(n): return re.sub(r'^(farming|medical|power tools):\s*', '', n, flags=re.I)
def title(n):
    n = n.replace(' / ', ', ').replace('/', ', ')
    n = re.sub(r'[:\\?*"<>|]', '', n)
    w = n.split(' ')
    small = {'and','or','of','with','in','on','a','the','to','per','for','+'}
    return ' '.join(x if (i and x in small) else (x[:1].upper()+x[1:]) for i,x in enumerate(w)).strip()
def wave(i):
    s, sub, p = i['section'], i['sub'], i['priority']
    if sub in ('6.1','8.1','8.2','8.3','3.1') and p=='P1': return 1
    if sub in ('3.1','8.1','6.1','6.3') and p=='P2': return 1
    if p=='P1' and s in (3,4,6,7,8,9): return 2
    if p=='P2' and s in (3,4,6,8,9,12): return 3
    if s in (5,7) and p in ('P1','P2'): return 4
    if p=='P3' and s in (3,4,6,8,9): return 4
    return 5
W1 = {('6.1','P1'):0,('3.1','P1'):1,('8.1','P1'):2,('8.3','P1'):3,('8.2','P1'):4,('3.1','P2'):5,('6.1','P2'):6,('6.3','P2'):7,('8.1','P2'):8}
PR = {'P1':0,'P2':1,'P3':2}
for n,i in enumerate(items): i['name']=clean(i['name']); i['idx']=n; i['wave']=wave(i)
items.sort(key=lambda i:(i['wave'], W1.get((i['sub'],i['priority']),9) if i['wave']==1 else PR[i['priority']], i['idx']))
def first_style(i):
    if i['sub'] in ('8.1','8.2'): return 'medieval'
    if i['section']==10: return 'setting-specific (see category)'
    if i['sub']=='8.4': return 'scifi_hard'
    return 'modern'
seen = {(i['folder'].split('/')[0], i['folder'].split('/')[1]) for i in orig}
STATES = "clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply"
q = []
for k,i in enumerate(items, start+1):
    a,b = i['sub'].split('.') if '.' in i['sub'] else (str(i['section']), None)
    cat = f"{a.zfill(2)}.{b.zfill(2)} {i['sub_name']}" if b else f"{a.zfill(2)} {i['sub_name']}"
    cat = re.sub(r'[:\\/?*"<>|]', '-', cat)
    name = title(i['name']); key=(cat,name)
    if key in seen: name += ' - ' + title(re.split(r' \(| variant| \[ANIM', i['detail'].strip('()'))[0])[:40].strip()
    n0, j = name, 2
    while (cat,name) in seen: name = f"{n0} {j}"; j += 1
    seen.add((cat,name))
    d = os.path.join(root, cat, name); os.makedirs(d, exist_ok=True)
    i.update(queue=k, folder=f"{cat}/{name}", status='queued', first_style=first_style(i), expansion=1)
    readme = os.path.join(d,'README.md')
    if not os.path.exists(readme):
        open(readme,'w').write(f"""# {name}

- Catalog entry (expansion 1, game-prop-catalog-expansion.md): {i['line']}
- This item: {i['name']} {i['detail']}  (section {i['sub']} {i['sub_name']})
- Priority: {i['priority']}   Expansion wave: {i['wave']}   Queue position: {k} (expansion items #{start+1}-#{start+len(items)})
- Animated: {'yes, animations come later (props first)' if i['anim'] else 'no'}
- First style to build: {i['first_style']} (then medieval / modern / scifi_hard as needed)
- States to consider: {STATES}
- Status: QUEUED

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
""")
    q.append(i)
json.dump(q, open(os.path.join(root,'catalog_queue_expansion.json'),'w'), indent=1, ensure_ascii=False)
from collections import Counter
wc = Counter(i['wave'] for i in q)
rng = {w:(min(i['queue'] for i in q if i['wave']==w), max(i['queue'] for i in q if i['wave']==w)) for w in wc}
with open(os.path.join(root,'QUEUE_EXPANSION.md'),'w') as f:
    f.write(f"""# Prop Library build queue – Expansion 1 (#{start+1}-#{start+len(q)})

Added 2026-12-16 at Ben's request to double the catalog. Source list: `game-prop-catalog-expansion.md`.
{len(q)} new items; the original queue (`QUEUE.md`, #1-#{start}) keeps its numbers and statuses.

## How this interleaves with the original queue
Ben's rule is cross-game items before niche ones, so the expansion does not simply wait until #{start}:
1. Finish the original wave 3 (P2 universal, up to #246).
2. Then expansion waves 1-3 (#{rng[1][0]}-#{rng[3][1]}: hand tools, containers, hand weapons, gear, then P1/P2 universal props).
3. Then original wave 4 (#247-#366), then expansion wave 4 (#{rng[4][0]}-#{rng[4][1]}: kits, vehicles, P3).
4. Then original wave 5 (#367-#{start}) and expansion wave 5 (#{rng[5][0]}-#{rng[5][1]}: setting-unique props and genre packs), niche last.

Waves: 1 = hand tools, containers, hand weapons, personal gear; 2 = other P1 universal; 3 = P2 universal;
4 = kits, vehicles, P3; 5 = setting-unique and genre packs. Props first, animations later.
""")
    wv=None
    for i in q:
        if i['wave']!=wv:
            wv=i['wave']; f.write(f"\n## Expansion wave {wv} ({wc[wv]} items)\n\n| # | Item | Pri | Anim | Folder | Status |\n|---|---|---|---|---|---|\n")
        f.write(f"| {i['queue']} | {title(i['name'])} | {i['priority']} | {'yes' if i['anim'] else ''} | {i['folder']} | {i['status']} |\n")
print(len(q), dict(sorted(wc.items())), rng)
