import sys, numpy as np, cv2
from PIL import Image
splash_p, logo_p, out = sys.argv[1:4]
S = np.array(Image.open(splash_p).convert('RGB'))
L = np.array(Image.open(logo_p).convert('RGB')).astype(np.float32)
bgc = L[0,0]
ml = np.clip((L - bgc).max(axis=2) / 200.0, 0, 1)  # soft logo mask (logo-only layout)
# find vertical/horizontal shift between logo-only and splash using edges
Sg = cv2.cvtColor(S, cv2.COLOR_RGB2GRAY).astype(np.float32)
best=None
for dy in range(-60,61):
    for dx in range(-6,7):
        m = np.roll(np.roll(ml,dy,0),dx,1)
        sc = (m*Sg).sum()
        if best is None or sc>best[0]: best=(sc,dy,dx)
_,dy,dx=best; print('shift',dy,dx)
m = np.roll(np.roll(ml,dy,0),dx,1)
hard = (m>0.02).astype(np.uint8)
hard = cv2.dilate(hard, np.ones((7,7),np.uint8))
# fill the logo hole with the smooth sky: remove stars with a median, then interpolate each row across the hole
sky = cv2.medianBlur(S, 9).astype(np.float32)
bg = S.astype(np.float32).copy()
ys,xs = np.where(hard>0)
for y in range(ys.min(), ys.max()+1):
    row = np.where(hard[y]>0)[0]
    if len(row)==0: continue
    a, b = row.min()-6, row.max()+6
    ca = sky[y, a-20:a].mean(axis=0); cb = sky[y, b:b+20].mean(axis=0)
    t = np.linspace(0,1,b-a)[:,None]
    bg[y, a:b] = ca*(1-t)+cb*t
fill = cv2.GaussianBlur(bg,(1,0),sigmaX=0.1,sigmaY=10)
bg = fill
sm = cv2.GaussianBlur(bg,(0,0),4)
w = cv2.GaussianBlur(cv2.dilate(hard,np.ones((15,15),np.uint8)).astype(np.float32),(0,0),4)[...,None]
bg = S.astype(np.float32)*(1-w) + sm*w
bg = np.clip(bg,0,255).astype(np.uint8)
soft = cv2.dilate(m.astype(np.float32), np.ones((3,3),np.uint8))
soft = cv2.GaussianBlur(np.clip(soft*3,0,1),(3,3),0)
soft = np.maximum(soft, cv2.dilate(m,np.ones((3,3),np.uint8)))
ys,xs = np.where(hard>0); y0,y1,x0,x1 = ys.min()-4, ys.max()+5, xs.min()-4, xs.max()+5
print('logo rect', x0,y0,x1,y1)
rgba = np.dstack([S[y0:y1,x0:x1], (np.clip(soft[y0:y1,x0:x1],0,1)*255).astype(np.uint8)])
Image.fromarray(bg).save(out+'/splash_background.jpg', quality=94, subsampling=0)
Image.fromarray(rgba).save(out+'/splash_logo.png', optimize=True)
# check recomposition
bgj = np.array(Image.open(out+'/splash_background.jpg')).astype(np.float32)
a = rgba[...,3:4]/255.0
comp = bgj.copy(); comp[y0:y1,x0:x1] = bgj[y0:y1,x0:x1]*(1-a)+rgba[...,:3]*a
print('recomp err', np.abs(comp-S).mean(), np.abs(comp-S)[y0:y1,x0:x1].mean())
Image.fromarray(comp.astype(np.uint8)).save('/tmp/assets/recomp.png')
# icon: the green mark, unmixed from the dark background and centred on a transparent square
mark = S[y0:y1, x0:x0+int((x1-x0)*0.27)].astype(np.float32)
dark = np.array([8,12,18],np.float32)
d = np.linalg.norm(mark-dark,axis=2)
green = mark[d>d.max()*0.9].mean(axis=0)
lm = L[y0-dy:y1-dy, x0:x0+int((x1-x0)*0.27)]
al = np.clip((lm-bgc).max(axis=2)/ (lm-bgc).max(),0,1)
al[al<0.08]=0
ys2,xs2=np.where(al>0.2); a0,a1,b0,b1=ys2.min(),ys2.max()+1,xs2.min(),xs2.max()+1
al=al[a0:a1,b0:b1]; h,w=al.shape; s2=int(max(h,w)*1.12)
sq=np.zeros((s2,s2,4),np.uint8); oy=(s2-h)//2; ox=(s2-w)//2
sq[...,:3]=green.astype(np.uint8); sq[oy:oy+h,ox:ox+w,3]=(al*255).astype(np.uint8)
Image.fromarray(sq).resize((256,256), Image.LANCZOS).save(out+'/autbot_icon.png')
