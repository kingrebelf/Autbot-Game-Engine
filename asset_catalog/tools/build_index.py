import re, json, sys, os
src, out = sys.argv[1], sys.argv[2]
lines = open(src, encoding='utf-8').read().splitlines()
SEC_NAMES = {}
items = []
sec = sub = None
def split_top(s):
    parts, depth, cur = [], 0, ''
    for ch in s:
        if ch in '([': depth += 1
        if ch in ')]': depth -= 1
        if ch == ',' and depth == 0:
            parts.append(cur); cur = ''
        else: cur += ch
    parts.append(cur)
    return [p.strip() for p in parts if p.strip()]
for ln in lines:
    m = re.match(r'^## (\d+)\. (.+)', ln)
    if m: sec = int(m.group(1)); SEC_NAMES[sec] = m.group(2).strip(); sub=None; continue
    m = re.match(r'^### (\d+\.\d+) (.+)', ln)
    if m: sub = (m.group(1), m.group(2).strip()); continue
    m = re.match(r'^- \[ \] (.+)', ln)
    if not m or sec is None or sec < 3: continue
    text = m.group(1)
    pr = 'P2'
    pm = re.match(r'(P[123]) (.+)', text)
    if pm: pr, text = pm.group(1), pm.group(2)
    if sec == 12: pr = 'P2'
    text = text.replace('`','')
    clean = re.sub(r'\s+',' ', re.sub(r'\*\*\[ANIM\]\*\*', '[ANIM]', text)).strip()
    pieces = split_top(text) if sec in (6, 8, 10, 11) else [text]
    for p in pieces:
        anim = '[ANIM]' in p
        base = re.sub(r'\s+', ' ', p.split('**[ANIM]**')[0]).strip(' .')
        name = re.split(r' – | \(', base)[0].strip()
        detail = re.sub(r'\s+',' ', re.sub(r'\*\*\[ANIM\]\*\*', '[ANIM]', p[len(name):])).strip(' –.')
        items.append(dict(section=sec, section_name=SEC_NAMES[sec], sub=sub[0] if sub else str(sec),
                          sub_name=sub[1] if sub else SEC_NAMES[sec], priority=pr,
                          anim=anim, name=name, detail=detail, line=clean))
json.dump(items, open(out, 'w'), indent=1, ensure_ascii=False)
print(len(items))
from collections import Counter
print(Counter((i['section'], i['priority']) for i in items))
