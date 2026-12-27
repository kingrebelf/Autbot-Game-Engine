import json,math,sys,urllib.request
def call(m,p):
    r=json.load(urllib.request.urlopen(urllib.request.Request("http://127.0.0.1:7992/rpc",json.dumps({"method":m,"params":p}).encode(),{"Content-Type":"application/json"}),timeout=600))
    if "result" not in r: raise SystemExit(str(r)[:400])
    return r["result"]
out=open('/mnt/raid0/abx/night/views.txt','w')
for name,b,kinds,corner in [("house",{"building":"suburban_house","x":30,"z":30,"era":"modern","region":"north_america"},["living"],0),("clinic",{"building":"clinic","x":-60,"z":90,"era":"modern","region":"north_america"},["lobby","waiting"],1)]:
    r=call("plan_building",dict(b,build=True,roof=True,nav=True,name=name,seed=1,max_entities=20000))
    fl=r["nav"]["buildings"][0]["floors"][0]
    fit=[q for k in kinds for q in fl["rooms"] if k in q["kind"]]
    q=max(fit,key=lambda q:abs((q["rect"][2]-q["rect"][0])*(q["rect"][3]-q["rect"][1])))
    x0,z0,x1,z1=q["rect"]; x0,x1,z0,z1=min(x0,x1),max(x0,x1),min(z0,z1),max(z0,z1); a,b2,c,d=x0+.5,x1-.5,z0+.5,z1-.5
    x,z,tx,tz=[(a,c,b2,d),(b2,c,a,d)][corner]
    t=call("query_terrain",{"x":x,"z":z}); g=t.get("height",t.get("y"))
    yaw=math.degrees(math.atan2(tx-x,-(tz-z)))%360
    print(name,"%.2f,%.2f,%.2f,%.0f,-8"%(x,z,fl["elevation"]+1.6-g,yaw),q["kind"],g,fl["elevation"],file=out,flush=True)
print(call("save_scene",{"path":"/mnt/raid0/abx/night/city.json"}),file=out)
