"""S18 Stack R5. Python with CadQuery 2.6.1 and trimesh 5.2.4. Units mm.
Local X right, Y down, Z back from window centre. World X right, Y away, Z up.
Input S18.step represents the ordered board. STL origins are on the print bed.
"""
import math, os
from pathlib import Path
import cadquery as cq
import trimesh

os.chdir(Path(__file__).resolve().parent)
W,H,D=122.,42.,30.
floor=H/2
wall,face,rear=1.5,1.5,1.6
mid,plate=12.5,1.5
seam=mid+plate
back_z=D-rear
pcb_z=16.3
top=pcb_z+1.6
bx,by=8.5,.85
lcd=-1.7
inv=-11.3
ridge=11.
holes=[(bx+x-50,by+18-y) for x,y in ((8,4),(80,4.5),(4,32),(34,32))]
ears=[(sx*57.6,sy) for sx in (-1,1) for sy in (-1,1)]
anchors=[(sx*56.25,-14.45) for sx in (-1,1)]
ports=[by+11.7,by-6.1]
tap,free=1.65,2.45  # M2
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

# Four short cross-screws engage the side columns of the front moulding.
# No screw goes through the circuit board or the face.
def across(x,sgn,z,d,depth):
    return cq.Workplane('XY').add(cq.Solid.makeCylinder(d/2,depth,
        cq.Vector(x,sgn*(floor+.1),z),cq.Vector(0,-sgn,0)))
def notch(x,sgn):
    return B(math.copysign(58.1,x),sgn*20.5,4.50,8.4,3.6,seam)
front=B(0,0,0,W,H,mid,2.2).cut(B(0,lcd,face,111,31,mid,.55))
front=front.cut(B(0,0,-.1,99,25,face+.2,1.05)).faces('<Z').edges().chamfer(.6)
# Open left lead gutter. The two screw axes remain in solid material.
front=front.cut(B(-56.0,.05,face,4.4,24.1,mid,.65))
ret=B(0,0,mid,W,H,plate,2.2).cut(B(0,lcd,mid-.1,110.9,30.9,plate+.2,.65))
for sign in [-1,1]:
    for y in (-5.2,6.8):
        ret=ret.union(B(54.55*sign,y,mid,3.2,5,plate,.55))
# Let the lamp lead reach the free zone above the SD daughterboard.
ret=ret.cut(B(-54,-10.45,mid-.1,8.4,4.5,plate+.2,.65))
# Main rear case and board supports, flat outside for printing.
back=B(0,0,seam,W,H,D-seam,2.2)
back=back.cut(B(0,0,seam-.1,W-2*wall,H-2*wall,back_z-seam+.1,.7))
back=back.faces('>Z').edges().chamfer(.4)
for x,y in holes:
    back=back.union(C(x,y,top,5.8,back_z-top+.1)).cut(C(x,y,top-.1,2.1,7.5))
for x,sgn in ears:
    front=front.cut(notch(x,sgn)).cut(across(x,sgn,8.45,tap,8.65))
    ret=ret.cut(notch(x,sgn))
    tab=B(math.copysign(58.1,x),sgn*20.35,4.8,7.8,2.7,seam-4.8+.15)
    tab=tab.intersect(B(0,0,4.75,W,H,seam-4.75+.2,2.2))
    back=back.union(tab).cut(across(x,sgn,8.45,free,2.65))
    back=back.cut(cq.Solid.makeCone(2.25,free/2,2.25-free/2,
             cq.Vector(x,sgn*(floor+.1),8.45),cq.Vector(0,-sgn,0)))
for y in ports:
    back=back.cut(B(W/2,y,seam-.1,6,14.8,25.85-seam+.1))
back=back.cut(B(bx-34.02,floor,seam-.1,8.4,5,25.5-seam+.1))
back=back.cut(B(bx+38.86,by+11.65,back_z-.1,10.6,6.1,rear+.2,1.1))
# Inverter in a shallow rear cap. Wires enter at its ends through the rear wall.
# The rear panel separates the inverter from S18. The housing stands on its own bottom.
cap=B(0,inv,D,118,12.6,ridge,2.25)
cap=cap.faces('>Z').edges().chamfer(.6)
cap=cap.cut(B(0,inv,D-.1,115,9.6,9.5,.75))
for sign in (-1,1):
    for q in (-1,1):
        cap=cap.union(B(sign*48.65,inv+q*3.95,D,1.45,1.95,9.5))
    back=back.cut(B(sign*51.65,-10.9,back_z-.1,6.2,5.6,rear+.2,.95))
for x,y in anchors:
    back=back.union(C(x,y,24.1,4.85,back_z-24.1+.1)).cut(C(x,y,D-4.8,tap,5.0))
    cap=cap.union(C(x,y,D,4.85,9.5)).cut(C(x,y,D-.1,free,ridge+.2)).cut(sink(x,y,D+ridge))
parts={'Bezel':front,'Retainer':ret,'Back':back,'InverterCap':cap}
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
env={'LCD metal':B(0,lcd,face,110,30,9),'LCD rear':B(0,lcd,face+9,105,28,3),
     'Inverter':B(0,inv,D+.45,95,8,8.5),'S18':pcb,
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
# Connector nose protrudes a few mm through the stop gap at the input end.
extras['input connector']=B(49.,inv,32.0,3.,5.,5.7)
test(parts,env)
test(parts,extras)
test(env,{k:v for k,v in extras.items() if 'PCB screw' in k})
print('PASS: S18 board holes, mounting heads, USB plug gauges and component envelopes')
for k in ['S18','Pico','SD','SW1','C6','RV1','FFC socket','L1','Switch']:
    box=env[k].val().BoundingBox()
    sweep=B(box.center.x,box.center.y,seam,box.xlen,box.ylen,box.zmax-seam)
    assert common(back,sweep)<.001,k
for y in ports:assert common(back,B(bx+51,y,seam,5,10,10))<.001

for x,y in anchors:
    assert common(cap,C(x,y,D,2,ridge))<.001
for x,sgn in ears:
    assert common(back,across(x,sgn,8.45,2,2.6))<.001
    assert common(ret,across(x,sgn,8.45,2,8.1))<.001
print('PASS: assembly sweeps, cross screws and cap screws')
# Transparent checks on the assumed wiring spaces.
route=[(-11.8,14.45),(-15.2,14.45),(-17.2,14.65),(-18.45,15.65),
       (-18.95,17.55),(-18.95,21.85),(-18.2,23.55),(-16.8,24.5),
       (-14.15,24.8),(2.95,24.8),(5.9,24.2),(8.25,21.7),(10.35,19.85),(11.85,19.6)]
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

lamp=B(-56.65,.15,5,2.3,22.65,5.6).union(B(-56.4,-10.4,9,1.9,3,5.3))
lamp=lamp.union(B(-54.1,-10.4,13.7,6.3,3.,3.)).union(B(-51.55,-10.4,15,3.6,3.,19.4))
lead=B(52.45,-10.65,24.,3.8,3.4,10.)
test({'lamp':lamp,'power':lead},{**parts,**env,**extras})
print('PASS: partial lamp and input lead corridors, not complete harnesses')
# Static checks for clamping, alignment, symmetry and the stepped profile.
assert abs(2*(H/2-12.5)-17)<1e-5 and abs(lcd+1.7)<1e-5
assert abs(front.val().BoundingBox().zmax-mid)<.0001
assert abs(ret.val().BoundingBox().zmax-seam)<.0001
assert min(pcb_z-(face+12),pcb_z-seam)>2.
for y in (-5.2,6.8):
    for sign in (-1,1):
        seat=B(sign*54,y,mid,1.5,4,.1)
        assert abs(common(ret,seat)-volume(seat))<.0001
print('PASS: four LCD lands, symmetric 99 x 25 aperture')
a=cq.Assembly(name='Stack_R5')
for (key,obj),rgb in zip(parts.items(),[(.92,.92,.86),(.16,.48,.48),(.24,.31,.36),(.17,.34,.38)]):
    a.add(stand(obj),name=key,color=cq.Color(*rgb))
    if key in ('Back','InverterCap'):obj=obj.rotate((0,0,0),(1,0,0),180)
    bounds=obj.val().BoundingBox()
    obj=obj.translate((-bounds.center.x,-bounds.center.y,-bounds.zmin))
    fn=key+'.stl'
    cq.exporters.export(obj,fn,tolerance=.025,angularTolerance=.1)
    m=trimesh.load(fn)
    assert m.is_volume and m.is_watertight and m.is_winding_consistent,key
    print(fn,m.extents.round(3),'mm',round(m.volume/1000,2),'cm3')
a.export('S18_Stack_R5.step')
layout=cq.Assembly(name='S18_layout')
layout.add(a,name='Housing')
env['FFC corridor']=flex
for key,obj in env.items():
    rgb={'S18':(.08,.53,.36),'LCD metal':(.68,.73,.75),'LCD rear':(.13,.43,.37),
         'Inverter':(.96,.56,.16),'FFC corridor':(.72,.62,.97)}.get(key,(.23,.29,.36))
    layout.add(stand(obj),name=key.replace(' ','_'),color=cq.Color(*rgb))
layout.export('S18_Layout_R5.step')
for name,n in [('S18_Stack_R5.step',4),('S18_Layout_R5.step',4+len(env))]:
    check=cq.importers.importStep(name)
    assert len(check.solids().vals())==n and all(s.isValid() for s in check.solids().vals())
    bb=check.val().BoundingBox()
    print(name,'solids',n,'overall W,D,H',*(round(v,3) for v in (bb.xlen,bb.ylen,bb.zlen)))
    assert all(abs(u-v)<.001 for u,v in zip((bb.xlen,bb.ylen,bb.zlen),(W,D+ridge,H)))
mass=sum(volume(p) for p in parts.values())
centroid=[round(sum(volume(p)*stand(p).val().Center().toTuple()[i] for p in parts.values())/mass,2) for i in range(3)]
assert .6<centroid[1]<D-.4
print('Empty uniform-shell centroid X,Y,Z',centroid,'mm; supporting depth 0.6..29.6 mm')
print('PASS')
