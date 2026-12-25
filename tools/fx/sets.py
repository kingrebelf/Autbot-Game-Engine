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
