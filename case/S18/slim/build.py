"""S18 Slim R4. Run with CadQuery 2.6.1, trimesh 5.2.4. Lengths in mm.
Design space: X toward USB, Y down from panel centre, Z depth from front.
Assembled STEP: X right, Y rear, Z up, desk at Z=0. STLs in print orientation.
"""
import math, os
from pathlib import Path
import cadquery as cq
import trimesh

os.chdir(Path(__file__).resolve().parent)
W,D=122.,31.
top_edge,split,floor=-17.2,17.2,29.2
wall,face,rear=1.6,1.6,1.8
mid,plate=12.8,1.6
seam=mid+plate
back_z=D-rear
pcb_z=16.6
top=pcb_z+1.6
bx,by=8.5,6.
inv=23.2
step=1.8
ledges=1.4
holes=[(bx+x-50,by+18-y) for x,y in ((8,4),(80,4.5),(4,32),(34,32))]
upper=[(s*57.9,-14.65) for s in (-1,1)]
lower=[(s*54.4,26.65) for s in (-1,1)]
aux=[(s*57.9,5.9) for s in (-1,1)]
ports=[by+11.7,by-6.1]
tap,free,boss=1.65,2.4,4.7 # M2 on the housing, M2.5 for the PCB
def B(x,y,z,a,b,h,r=0):
    p=cq.Workplane('XY',origin=(x,y,z)).rect(a,b).extrude(h)
    return p.edges('|Z').fillet(r) if r else p
def C(x,y,z,d,h):
    return cq.Workplane('XY',origin=(x,y,z)).circle(d/2).extrude(h)
def sink(x,y,z): # 90 deg. Entry diameter 4.3 mm
    return cq.Solid.makeCone(free/2,2.25,2.25-free/2,cq.Vector(x,y,z-(2.15-free/2)))
def stand(obj):
    return obj.rotate((0,0,0),(1,0,0),-90).translate((0,0,floor))
def volume(p):return sum(s.Volume() for s in p.solids().vals())
def common(p,q):
    a,b=p.val().BoundingBox(),q.val().BoundingBox()
    for u in 'xyz':
        if min(getattr(a,u+'max'),getattr(b,u+'max'))-max(getattr(a,u+'min'),getattr(b,u+'min'))<1e-5:return 0.
    return volume(p.intersect(q))
def test(items,others=None):
    errors=[]
    for i,(name,a) in enumerate(items.items()):
        for n,b in (list(items.items())[i+1:] if others is None else others.items()):
            v=common(a,b)
            if v>1e-5:errors.append((name,n,v))
    assert not errors,errors
# LCD bezel. No through holes on its front.
front=B(0,0,0,W,34.4,mid,2.25).cut(B(0,0,face,111,31,mid,.55))
front=front.cut(B(0,1.7,-.1,99,25,face+.2,.95)).faces('<Z').edges().chamfer(.5)
# Route from lower left metal corner to lamp end of the base pocket.
front=front.cut(B(-53.4,13.65,face,9.4,8.9,mid,.6))
# The other three corners are guides. The lower left has a narrow cable relief.
for x,y in upper+aux:
    front=front.cut(C(x,y,mid-8.1,tap,8.4))
# Front section of the foot. Recessed fascia, open at rear until the retainer is installed.
foot=B(0,inv,step,W,12,mid-step,1.75)
foot=foot.faces('<Z').edges().chamfer(.45)
foot=foot.cut(B(0,inv,step+face,W-2*wall,12-2*ledges,mid,.6))
foot=foot.cut(B(-53.4,17.7,step+face,9.4,5,mid,.6))
for s in (-1,1):
    for q in (-1,1):
        foot=foot.union(B(s*48.7,inv+q*3.9,step+face-.1,1.55,1.7,1.65))
for x,y in lower:
    foot=foot.union(C(x,y,step+face-.1,boss,mid-step-face+.1)).cut(C(x,y,mid-8.1,tap,8.4))
# One flat part holds the panel by its short metal edges and closes the inverter bay.
ret=B(0,6.,mid,W,46.4,plate,2.1).cut(B(0,0,mid-.1,110.85,30.9,plate+.2,.65))
for s in (-1,1):
    for y in (-8,8):
        ret=ret.union(B(54.55*s,y,mid,3.2,6,plate,.65))
# Low voltage lead goes around the lower edge of the PCB. No rear opening at lamp end.
ret=ret.cut(B(47.3,24.95,mid-.1,8.8,5.35,plate+.2,.9))
for x,y in upper+lower+aux:
    ret=ret.cut(C(x,y,mid-.1,free,plate+.2))
    if (x,y) in aux:ret=ret.cut(sink(x,y,seam))
# Rear tray. The populated board is parallel to the front; parts face the rear cover.
back=B(0,6,seam,W,46.4,D-seam,2.1)
back=back.cut(B(0,6,seam-.1,W-2*wall,46.4-2*wall,back_z-seam+.1,.6))
back=back.faces('>Z').edges().chamfer(.45)
for x,y in holes:
    back=back.union(C(x,y,top,5.8,back_z-top+.1)).cut(C(x,y,top-.1,2.1,7.5))
for x,y in upper+lower:
    back=back.union(C(x,y,seam,boss,back_z-seam+.1)).cut(C(x,y,seam-.1,free,D-seam+.2))
    back=back.cut(sink(x,y,D))
for y in ports:
    back=back.cut(B(W/2,y,seam-.1,6,14.8,26.1-seam+.1))
back=back.cut(B(bx-34.02,floor,seam-.1,8.4,5,25.5-seam+.1))
back=back.cut(B(bx+38.86,by+11.65,back_z-.1,10.6,6.1,rear+.2,1.1))
parts={'Bezel':front,'Foot':foot,'Retainer':ret,'Back':back}
for k,v in parts.items():
    assert len(v.solids().vals())==1 and v.val().isValid(),k
    print(k,'valid',round(volume(v),2),'mm3')
test(parts)
print('PASS: 4 solids, no mutual interference')
# Verify exact board, slot and four mounting axes against the recovered S18 STEP.
pcb=cq.importers.importStep('S18.step').translate((bx-50,by+18,pcb_z))
proxy=B(bx,by,pcb_z,100,36,1.6)
for x,y in holes:proxy=proxy.cut(C(x,y,pcb_z-.1,3.2,2))
proxy=proxy.cut(B(bx+2.5,by-6.1,pcb_z-.1,10,14.8,2,.5))
assert abs(common(proxy,pcb)-volume(pcb))<.001 and abs(volume(pcb)-volume(proxy))<.001
env={'LCD metal':B(0,0,face,110,30,9),'LCD rear':B(0,0,face+9,105,28,3),
     'Inverter':B(0,inv,step+face+.35,95,8,8.5),'S18':pcb,
     'C6':B(bx-26.41,by-6.4,top,8.5,13,9.5),'RV1':B(bx-43.3,by+.55,top,6.5,7.5,8),
     'L1':B(bx-16.3,by-3.48,top,10,10,5.3),'SW1':B(bx-34.02,by+15.8,top,7.4,8,7),
     'Pico':B(bx+24,by-6.1,top,51,21,4.9),'SD':B(bx-56.71,by+4.7,top,19.56,25.4,9),
     'FFC socket':B(bx+12,by+14.4,top,23,6.5,2.8),'Switch':B(bx+38.86,by+11.65,top,8.5,5.6,6)}
extras={}
for i,y in enumerate(ports):
    extras['USB plug '+str(i)]=B(bx+60,y,top+(2 if i==0 else 3)-4.6,18,13.5,9.2)
for i,(x,y) in enumerate(holes):
    extras['PCB screw '+str(i)]=C(x,y,pcb_z-1.8,5,1.8)
    for n,b in env.items():
        if n not in ['S18','LCD metal','LCD rear']:
            assert common(C(x,y,top,5.8,back_z-top),b)<.0001,(i,n)
test(parts,env)
test(parts,extras)
test(env,{k:v for k,v in extras.items() if 'PCB screw' in k})
print('PASS: S18 board holes, mounting heads, USB plug gauges and component envelopes')
for k in ['S18','Pico','SD','SW1','C6','RV1','FFC socket','L1','Switch']:
    box=env[k].val().BoundingBox()
    sweep=B(box.center.x,box.center.y,seam,box.xlen,box.ylen,box.zmax-seam)
    assert common(back,sweep)<.001,k
for y in ports:assert common(back,B(bx+51,y,seam,5,10,10))<.001
for x,y in upper+lower:
    assert common(back,C(x,y,seam,2,D-seam))<.001
    assert common(ret,C(x,y,mid,2,plate))<.001
print('PASS: insertion and rear screw paths')
# Flexible ribbon corridor in section (Y down, Z depth). No termination or connector tails.
route=[(-10.7,14.7),(-12.95,14.9),(-14.35,15.85),(-14.85,17.45),
       (-14.85,21.9),(-14.35,23.4),(-12.8,24.6),(-10.7,24.9),
       (8,24.9),(11.1,24.25),(13.4,22),(15.5,20.05),(17.05,19.8)]
def corridor(x,w,pts):
    return cq.Workplane('YZ',origin=(x-w/2,0,0)).polyline(pts).close().extrude(w)
# Offset the polyline to both sides along its normal to model a 0.7 mm ribbon allowance.
def offset(i,g):
    y,z=route[i]
    a,b=route[max(i-1,0)],route[min(i+1,len(route)-1)]
    k=g/math.dist(a,b)
    return (y+(b[1]-a[1])*k,z-(b[0]-a[0])*k)
indices=list(range(len(route)))
flex=corridor(bx+12,20,[offset(i,.35) for i in indices]+[offset(i,-.35) for i in indices[::-1]])
test({'FFC':flex},{**parts,**env,**extras})
print('PASS: trial FFC corridor, exposed run',round(sum(math.dist(a,b) for a,b in zip(route,route[1:])),2),'mm')
# Limited checks on the passages, not a simulation of the wiring harness or insulation.
lamp=B(-53.3,17.9,5,5.8,5.0,5.7).union(B(-56.45,14.5,5,2.4,5.2,5.7))
lead=B(47.3,25.8,12.3,5.6,2.9,10)
test({'lamp exit':lamp,'input lead':lead},{**parts,**env})
print('PASS: lamp exit and input lead openings')
a=cq.Assembly(name='Slim_R4')
for (key,obj),rgb in zip(parts.items(),[(.9,.9,.85),(.12,.3,.34),(.16,.47,.47),(.23,.29,.34)]):
    a.add(stand(obj),name=key,color=cq.Color(*rgb))
    if key=='Back':obj=obj.rotate((0,0,0),(1,0,0),180)
    bounds=obj.val().BoundingBox()
    obj=obj.translate((-bounds.center.x,-bounds.center.y,-bounds.zmin))
    fn=key+'.stl'
    cq.exporters.export(obj,fn,tolerance=.025,angularTolerance=.1)
    m=trimesh.load(fn)
    assert m.is_volume and m.is_watertight and m.is_winding_consistent,key
    print(fn,m.extents.round(3),'mm',round(m.volume/1000,2),'cm3')
a.export('S18_Slim_R4.step')
layout=cq.Assembly(name='S18_layout')
layout.add(a,name='Housing')
env['FFC corridor']=flex
for key,obj in env.items():
    rgb={'S18':(.08,.53,.36),'LCD metal':(.68,.73,.75),'LCD rear':(.13,.43,.37),
         'Inverter':(.96,.56,.16),'FFC corridor':(.72,.62,.97)}.get(key,(.23,.29,.36))
    layout.add(stand(obj),name=key.replace(' ','_'),color=cq.Color(*rgb))
layout.export('S18_Layout_R4.step')
for name,n in [('S18_Slim_R4.step',4),('S18_Layout_R4.step',4+len(env))]:
    check=cq.importers.importStep(name)
    assert len(check.solids().vals())==n and all(s.isValid() for s in check.solids().vals())
    bb=check.val().BoundingBox()
    print(name,'solids',n,'overall W,D,H',*(round(v,3) for v in (bb.xlen,bb.ylen,bb.zlen)))
    assert all(abs(u-v)<.001 for u,v in zip((bb.xlen,bb.ylen,bb.zlen),(W,D,46.4)))
mass=sum(volume(p) for p in parts.values())
centroid=[round(sum(volume(p)*stand(p).val().Center().toTuple()[i] for p in parts.values())/mass,2) for i in range(3)]
assert 2.25<centroid[1]<30.55
print('Empty uniform-shell centroid X,Y,Z',centroid,'mm; supporting depth 2.25..30.55 mm')
print('PASS')
