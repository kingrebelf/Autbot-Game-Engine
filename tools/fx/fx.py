#!/usr/bin/env python3
"""fx.py EXE OUT SCENE set[,set] [k=v...]: starts the engine (GPU 2 unless the environment says, port PORT or 7863), takes the shots of the sets."""
import json,os,subprocess,sys,time,urllib.request
exe,out,scene,sets=sys.argv[1:5]; rest=sys.argv[5:]; P=int(os.environ.get("PORT",7863))
W="/mnt/raid0/autbot-fx/particles"; out=os.path.abspath(out); os.makedirs(out,exist_ok=True)
env=dict(dict(DRI_PRIME="pci-0000_84_00_0!",MESA_VK_DEVICE_SELECT_FORCE_DEFAULT_DEVICE="1"),**os.environ,AUTBOT_CACHE_DIR="/mnt/raid0/autbot-fx/particles-work/cache"+str(P))
cmd=[os.path.abspath(exe),"headless","--no-audio","--port",str(P),"--scene",scene,"--preset","high","--size","1600x900"]
for r in rest: cmd+=["--set",r]
log=open(out+"/engine.log","w"); p=subprocess.Popen(cmd,cwd=W,env=env,stdout=log,stderr=log)
def call(m,a={},t=280,quiet=False):
    r=urllib.request.Request(f"http://127.0.0.1:{P}/rpc",json.dumps({"method":m,"params":a}).encode(),{"content-type":"application/json"})
    j=json.loads(urllib.request.urlopen(r,timeout=t).read())
    if j.get("error") and not quiet: print(m,json.dumps(j["error"])[:400],flush=True)
    return j.get("result")
def shot(n,**a):
    t0=time.time(); call("screenshot",dict(width=1600,height=900,path=f"{out}/{n}.jpg",**a)); print(n,round(time.time()-t0,1),flush=True)
def h(x,z): return call("query_terrain",{"points":[[x,z]]})[0]["height"]
def spawn(pr,x,y,z,**st):
    a={"preset":pr,"position":[x,y,z]}
    if st: a["style"]=st
    r=call("spawn_particles",a); return r["ids"] if r else []
def stop(): call("stop_particles",{"all":True,"now":True})
def site():
    s=call("find_sites",{"x":0,"z":0,"radius":1500,"count":1,"size":60}) or []
    s=s.get("sites",s) if isinstance(s,dict) else s
    return s
try:
    t0=time.time()
    while True:
        if p.poll() is not None: print("exited",open(out+"/engine.log").read()[-1500:]); sys.exit(1)
        try: call("get_state",{},5); break
        except Exception:
            if time.time()-t0>280: print("no start"); sys.exit(1)
            time.sleep(1)
    print("ready",round(time.time()-t0),flush=True)
    call("set_settings",{"weather":"fair","time_scale":0,"time_of_day":14})
    exec(open(os.path.join(os.path.dirname(os.path.abspath(__file__)),"sets.py")).read())
    for s in sets.split(","): SETS[s]()
finally:
    p.terminate()
    try: p.wait(20)
    except Exception: p.kill()
