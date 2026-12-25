import zlib,json,struct,numpy as np
b=open('/home/claude/wt-clothes/assets/human/people.bin','rb').read()
n=struct.unpack('<I',b[4:8])[0]
h=json.loads(zlib.decompress(b[8:8+n])); d=b[8+n:]
def raw(k):
    a=h['arrays'][k]; return zlib.decompress(d[a[2]:a[2]+a[3]])
def u16(k):
    r=np.frombuffer(raw(k),np.uint8); m=len(r)//2; return (r[:m].astype(np.uint16)|(r[m:].astype(np.uint16)<<8))
base=u16('base').astype(np.int16).reshape(-1,3)*h['base_scale']
bv=u16('body/v'); t=u16('body/tri'); tri=bv[t.reshape(3,-1).T]
J={k:base[v].mean(0) for k,v in h['joints'].items()}
