import json, re, os, sys, shutil
items = json.load(open(sys.argv[1])); root = sys.argv[2]
shutil.rmtree(root, ignore_errors=True); os.makedirs(root)
def clean(n):
    n = re.sub(r'^(farming|medical|power tools):\s*', '', n, flags=re.I)
    return n
def title(n):
    n = n.replace(' / ', ', ').replace('/', ', ')
    n = re.sub(r'[:\\?*"<>|]', '', n)
    w = n.split(' ')
    small = {'and','or','of','with','in','on','a','the','to','per','for','+'}
    return ' '.join(x if (i and x in small) else (x[:1].upper()+x[1:]) for i,x in enumerate(w)).strip()
DONE = {  # existing finished assets in Game Asset Paks
 ('6.1','axe'): 'Industrial Hatchet (modern/industrial) - ../../../Industrial Hatchet',
 ('6.1','pickaxe'): 'Industrial Pickaxe (modern/industrial) - ../../../Industrial Pickaxe',
 ('6.1','drill'): 'Mining Drill (modern/industrial) - ../../../Mining Drill',
}
def wave(i):
    s, sub, p = i['section'], i['sub'], i['priority']
    nm=i['name'].lower()
    if sub in ('6.1','8.1','8.2','8.3','3.1') and p=='P1': return 1
    if sub in ('3.1','8.1') and p=='P2': return 1
    if sub=='6.1' and p=='P2' and nm in CORE: return 1
    if p=='P1' and s in (3,4,6,8,9): return 2
    if p=='P2' and s in (3,4,6,8,9,12): return 3
    if s in (5,7) and p in ('P1','P2'): return 4
    if p=='P3' and s in (3,4,6,8,9): return 4
    if s in (10,11): return 5
    return 5
# Ben's order inside wave 1: hand tools, barrels/containers, lockers, hand weapons
CORE={'saw','chisel','wrench','screwdriver','pliers','crowbar / pry bar','hoe','rake','scythe','sickle','pitchfork','light source handheld','fishing rod'}
W1 = {('6.1','P1'):0,('3.1','P1'):1,('8.1','P1'):2,('8.3','P1'):3,('8.2','P1'):4,('3.1','P2'):5,('6.1','P2'):6,('8.1','P2'):7}
PR = {'P1':0,'P2':1,'P3':2}
for n,i in enumerate(items):
    i['name'] = clean(i['name']); i['idx']=n; i['wave']=wave(i)
items.sort(key=lambda i:(i['wave'], W1.get((i['sub'],i['priority']),9) if i['wave']==1 else PR[i['priority']], i['idx']))
def first_style(i):
    if i['sub'] in ('8.1','8.2') or i['section']==10: return 'medieval' if i['section']!=10 else 'setting-specific (see category)'
    if i['sub']=='8.4': return 'scifi_hard'
    return 'modern'
STATES = "clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply"
q, seen = [], {}
for k,i in enumerate(items, 1):
    cat = f"{i['sub'].split('.')[0].zfill(2)}.{i['sub'].split('.')[1].zfill(2)} {i['sub_name']}" if '.' in i['sub'] else f"{str(i['section']).zfill(2)} {i['sub_name']}"
    cat = re.sub(r'[:\\/?*"<>|]', '-', cat)
    name = title(i['name']); key=(cat,name)
    if key in seen: name += ' - ' + title(re.split(r' \(| variant| \[ANIM', i['detail'].strip('()'))[0])[:40].strip()
    seen[key]=1
    d = os.path.join(root, cat, name); os.makedirs(d, exist_ok=True)
    done = DONE.get((i['sub'], i['name'].lower()))
    status = f"BUILT: {done}. Other styles still to do." if done else "QUEUED"
    i.update(queue=k, folder=f"{cat}/{name}", status='built' if done else 'queued', first_style=first_style(i))
    open(os.path.join(d,'README.md'),'w').write(f"""# {name}

- Catalog entry: {i['line']}\n- This item: {i['name']} {i['detail']}  (section {i['sub']} {i['sub_name']})
- Priority: {i['priority']}   Build wave: {i['wave']}   Queue position: {k} of {len(items)}
- Animated: {'yes, animations come later (props first)' if i['anim'] else 'no'}
- First style to build: {i['first_style']} (then medieval / modern / scifi_hard as needed)
- States to consider: {STATES}
- Status: {status}

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
""")
    q.append(i)
json.dump(q, open(os.path.join(root,'catalog_queue.json'),'w'), indent=1, ensure_ascii=False)
with open(os.path.join(root,'QUEUE.md'),'w') as f:
    f.write("# Prop Library build queue\n\nOrder: wave 1 = hand tools, containers/barrels/lockers, hand weapons; wave 2 = other P1 universal props; wave 3 = P2 universal; wave 4 = kits, vehicles, P3; wave 5 = setting-unique and genre packs. Props are built first, animations later.\n\n")
    wv=None
    for i in q:
        if i['wave']!=wv:
            wv=i['wave']; f.write(f"\n## Wave {wv}\n\n| # | Item | Pri | Anim | Folder | Status |\n|---|---|---|---|---|---|\n")
        f.write(f"| {i['queue']} | {title(i['name'])} | {i['priority']} | {'yes' if i['anim'] else ''} | {i['folder']} | {i['status']} |\n")
print(len(q)); from collections import Counter; print(Counter(i['wave'] for i in q))
