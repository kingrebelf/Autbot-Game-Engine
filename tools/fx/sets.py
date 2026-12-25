X,Z=0.0,0.0
def pad():
    global X,Z
    if X: return
    X,Z=60.0,40.0
    call("edit_terrain",{"kind":"flatten","x":X,"z":Z,"radius":45,"falloff":12})
    call("edit_terrain",{"kind":"clear","x":X,"z":Z-30,"radius":60})
ROW=["campfire","smoke","steam","sparks","fire","blaze"]
BUR=["dust","splash","explosion","leaves","snow","magic"]
LIGHTS={"day":dict(time_of_day=13),"low":dict(time_of_day=17.6),"night":dict(time_of_day=23)}
def cam(d=13,yaw=0,up=1.8,pitch=4): 
    import math
    a=math.radians(yaw); return dict(x=X-math.sin(a)*d,z=Z+math.cos(a)*d,y=h(X,Z)+up,yaw=yaw,pitch=pitch)
def rows(names,tag,wait,lights=LIGHTS,yaws={"low":262}):
    import math
    pad(); y=h(X,Z)
    for l,s in lights.items():
        call("set_settings",s); yaw=yaws.get(l,0); c=cam(14,yaw)
        shot("warm",**c); stop(); a=math.radians(yaw)
        for i,n in enumerate(names):
            o=(i-(len(names)-1)/2)*3.3; r=call("spawn_particles",{"preset":n,"position":[X+math.cos(a)*o,y+0.1,Z+math.sin(a)*o]},quiet=True)
        call("step",{"seconds":wait}); shot(f"{tag}_{l}",**c)
    stop()
def run(): rows(ROW,"run",7)
def burst(): rows(BUR,"burst",0.45)
def boom():
    pad(); y=h(X,Z)
    for l,s in {"day":LIGHTS["day"],"night":LIGHTS["night"]}.items():
        call("set_settings",s); c=cam(38,0,3,7)
        for t in (0.08,0.5,1.5,4.0):
            shot("warm",**c); stop(); call("explode",{"position":[X,y+0.8,Z],"energy_kg_tnt":4}); call("step",{"seconds":t}); shot(f"boom_{l}_{t}",**c)
    stop()
def close():
    pad(); y=h(X,Z); 
    for l in ("day","low","night"):
        call("set_settings",LIGHTS[l]); yaw={"low":262}.get(l,0)
        for n in ("campfire","smoke","blaze"):
            c=cam(4.0 if n=="campfire" else 9,yaw,1.5,2 if n=="campfire" else 14); stop(); call("spawn_particles",{"preset":n,"position":[X,y+0.05,Z]},quiet=True); shot("warm",**c); call("step",{"seconds":6}); shot(f"close_{n}_{l}",**c)
    stop()
SETS=dict(run=run,burst=burst,boom=boom,close=close)
ROAD=None
def road(surface=None,**k):
    """A straight piece of road on the pad: (x, z, yaw) at its middle."""
    global ROAD
    pad()
    call("edit_terrain",{"kind":"flatten","x":X,"z":Z,"radius":140,"falloff":30,"height":h(X,Z)})
    call("edit_terrain",{"kind":"clear","x":X,"z":Z,"radius":150})
    r=call("plan_road",dict({"from":[X-120,Z],"to":[X+120,Z],"build":True,"name":"fxroad"},**k)); print(json.dumps(r)[:600],flush=True); call("step",{"seconds":1})
def car(tag,scenes,throttle,brake,hand,secs,start,shots,wet=0,hour=14,**k):
    road(**k); call("set_settings",{"weather":"rain" if wet else "fair","time_of_day":hour,"wetness":wet if wet else 0})
    y=h(X,Z); c=lambda dx,dz,up,yaw,p:dict(x=X+dx,z=Z+dz,y=y+up,yaw=yaw,pitch=p)
    v=call("vehicle_spawn",{"model":"procedural","config":"sedan","position":[X+start,Z+1.8],"yaw":90,"paint":"#8a1512"}); shot("warm",**c(*scenes[0]))
    if not v: return
    i=v["id"]; call("step",{"seconds":1}); call("vehicle_control",{"id":i,"throttle":throttle,"brake":brake,"handbrake":hand,"steer":0})
    for n,s in enumerate(secs):
        call("step",{"seconds":s}); st=call("vehicle_state",{"id":i}); pos=st.get("position",[X,0,Z]); print(tag,st.get("speed_kmh"),[ (w.get("surface"),w.get("slip")) for w in st.get("wheels",[])],pos,flush=True)
        dx=pos[0]-X
        for m,(ox,oz,up,yaw,p) in enumerate(scenes): shot(f"{tag}_{n}_{m}",**c(dx+ox,oz,up,yaw,p))
    call("vehicle_remove",{"id":i}); stop()
def slide(tag,hour,**k):
    """Up to speed, then the handbrake and a turn: the locked and spinning tyres smoke."""
    road(**k); call("set_settings",{"weather":"fair","time_of_day":hour,"wetness":0}); y=h(X,Z)
    v=call("vehicle_spawn",{"model":"procedural","config":"sedan","position":[X-85,Z+1.8],"yaw":90,"paint":"#8a1512"}); i=v["id"]
    shot("warm",x=X,z=Z+14,y=y+1.6,yaw=0,pitch=0); call("step",{"seconds":1}); call("vehicle_control",{"id":i,"throttle":1}); call("step",{"seconds":5.5})
    call("vehicle_control",{"id":i,"throttle":1,"handbrake":1,"steer":-0.8})
    for n in range(3):
        call("step",{"seconds":0.8 if n<2 else 1.6}); st=call("vehicle_state",{"id":i}); q=st["position"]; print(tag,st.get("speed_kmh"),[(w.get("surface"),w.get("slip")) for w in st.get("wheels",[])],q,flush=True)
        shot(f"{tag}_{n}_0",x=q[0]-4,z=q[2]+9,y=y+1.5,yaw=20,pitch=-2); shot(f"{tag}_{n}_1",x=q[0]-13,z=q[2]+3,y=y+1.8,yaw=75,pitch=-1)
    call("vehicle_remove",{"id":i}); stop()
def burnout(): slide("slide",14)
def burnlow(): slide("slidelow",17.6)
def wetroad(): car("wet",[(-9,7,1.4,50,-1),(-14,2,1.3,88,0)],1,0,0,[5.5],-100,None,wet=1,hour=15)
def dirt():
    global road
    pad(); call("edit_terrain",{"kind":"flatten","x":X,"z":Z,"radius":140,"falloff":30,"height":h(X,Z)}); call("edit_terrain",{"kind":"clear","x":X,"z":Z,"radius":150})
    r=call("plan_highways",{"places":[[X-130,Z],[X+130,Z]],"kind":"dirt","surface":"dirt","style":"direct","ways":1,"build":True,"name":"fxdirt"}); print(json.dumps(r)[:500],flush=True); call("step",{"seconds":1})
    keep=road; road=lambda **k: None
    car("dirt",[(-9,8,1.6,50,0),(-22,5,3,80,-2)],1,0,0,[5],-90,None); road=keep
SETS.update(burnout=burnout,burnlow=burnlow,wetroad=wetroad,dirt=dirt)
