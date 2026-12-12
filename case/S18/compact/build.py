"""S18 Compact R2, mm. Run with CadQuery 2.6.1 and trimesh 5.2.4.
View from rear, X towards USB, Y towards red button, Z from front to rear.
All dimensions relative to LCD centre in XY. No assets beyond S18.step required.
"""
from pathlib import Path
import os
import cadquery as cq
import trimesh

os.chdir(Path(__file__).resolve().parent)
W,H,D=122,49,31
CY=-3.5
wall,face,lid=1.6,1.6,1.8
radius=3.4
mid=face+10.0
bridge=1.6
seam=mid+bridge
zback=D-lid
pcb_z=16.4
pcbt=1.6
top=pcb_z+pcbt
bx,by=8.5,-2.8
# S18 NPTH centres in rear photograph orientation, mm from PCB top left.
holes=[(bx+x-50,by+18-y) for x,y in ((8,4),(80,4.5),(4,32),(34,32))]
joints=[(s*x,y,d) for s in (-1,1) for x,y,d in [(46,18.15,5.1),(55.8,-24.45,6)]]
ports=[by+11.7,by-6.1]
inv=-21.7
tap,free=2.1,2.95
def B(x,y,z,a,b,h,r=0):
    p=cq.Workplane('XY',origin=(x,y,z)).rect(a,b).extrude(h)
    return p.edges('|Z').fillet(r) if r else p
def C(x,y,z,d,h):
    return cq.Workplane('XY',origin=(x,y,z)).circle(d/2).extrude(h)
def shell(z,h):
    return B(0,CY,z,W,H,h,radius)
def cavity(z,h):
    return B(0,CY,z,W-2*wall,H-2*wall,h,radius-wall)

# One peripheral frame with four short LCD lands and a continuous inverter cover.
front=shell(0,mid).cut(cavity(face,mid+1))
front=front.cut(B(0,1.7,-1,99,25,face+2,.95)).faces('<Z').edges().chamfer(.55)
frame=shell(mid,bridge).cut(B(0,0,mid-.2,110.9,30.9,bridge+.4,.65))
for s in [-1,1]:
    for y in (-8,8):
        frame=frame.union(B(54.55*s,y,mid,3.2,6,bridge,.65))
    # Keep open passages near the short ends of the inverter.
    frame=frame.cut(B(54.25*s,-17.55,mid-.2,7,6.1,bridge+.4,1))
    # Four guide surfaces on the front. Leave a route along the left wall for lamp leads.
    front=front.union(B(s*56.05,0,face-.1,1.2,5.4,4.1,.36))
    front=front.union(B(s*30,16.1,face-.1,16,1.3,4.1,.35))
# The inverter shares the front wall, partition and the thin clamp frame.
front=front.union(B(0,-16.075,face-.1,96.2,1.25,mid-face+.1))
for s in [-1,1]:
    for q in [-1,1]:
        front=front.union(B(s*48.7,inv+q*3.9,face-.1,1.5,1.65,1.6))
# Rear prints exterior down; all four PCB bosses grow directly from it.
back=shell(seam,D-seam).cut(cavity(seam-.2,zback-seam+.2)).faces('>Z').edges().chamfer(.5)
for x,y in holes:
    back=back.union(C(x,y,top,5.8,zback-top+.1)).cut(C(x,y,top-.1,tap,7.5))
for x,y,d in joints:
    front=front.union(C(x,y,face-.1,d,mid-face+.1)).cut(C(x,y,mid-7.5,tap,8))
    frame=frame.cut(C(x,y,mid-.1,free,bridge+.2))
    back=back.union(C(x,y,seam,d,zback-seam+.1)).cut(C(x,y,seam-.1,free,D-seam+1))
    # Full-length countersunk screws, flush rear.
    sink=cq.Solid.makeCone(free/2,2.8,2.8-free/2,cq.Vector(x,y,D-(2.7-free/2)),cq.Vector(0,0,1))
    back=back.cut(sink)
# Rearward-facing slot ceilings are supported by the outer face in print orientation.
for y in ports:
    back=back.cut(B(W/2,y,seam-.1,6,14.8,25.9-seam+.1))
back=back.cut(B(bx-34.02,20,seam-.1,8.2,5,25.2-seam+.1))
back=back.cut(B(bx+38.86,by+11.65,zback-.1,10.6,6.1,lid+.2,1.15))
parts={'Front':front,'Retainer':frame,'Back':back}
def volume(p):
    return sum(s.Volume() for s in p.solids().vals())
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
for k,v in parts.items():
    assert len(v.solids().vals())==1 and v.val().isValid(),k
    print(k,round(volume(v),2),'mm3')
test(parts)
# Import the board of record and check the screw axes against it, not just a drawing.
pcb=cq.importers.importStep('S18.step').translate((bx-50,by+18,pcb_z))
proxy=B(bx,by,pcb_z,100,36,1.6)
for x,y in holes:proxy=proxy.cut(C(x,y,pcb_z-.1,3.2,2))
proxy=proxy.cut(B(bx+2.5,by-6.1,pcb_z-.1,10,14.8,2,.5))
assert abs(common(proxy,pcb)-volume(pcb))<.001 and abs(volume(pcb)-volume(proxy))<.001
# Mechanical estimates. Flex and lead routes must be confirmed on the assembled unit.
env={'LCD metal':B(0,0,face,110,30,9),'LCD rear':B(0,0,face+9,105,28,3),
     'Inverter':B(0,inv,face+.35,95,8,8.5),'S18':pcb,
     'C6':B(bx-26.41,by-6.4,top,8.5,13,9.5),'RV1':B(bx-43.3,by+.55,top,6.5,7.5,8),
     'L1':B(bx-16.3,by-3.48,top,10,10,5.3),'SW1':B(bx-34.02,by+15.8,top,7.4,8,7),
     'Pico':B(bx+24,by-6.1,top,51,21,4.9),'SD':B(bx-56.71,by+4.7,top,19.56,25.4,9),
     'FFC socket':B(bx+12,by+14.4,top,23,6.5,2.8),'Switch':B(bx+38.86,by+11.65,top,8.5,5.6,6),
     'FFC turn':B(bx+12,by-20.25,seam+.6,20.4,3.1,13.4)}
for i,y in enumerate(ports):
    env['USB plug '+str(i)]=B(bx+60,y,top+(2 if i==0 else 3)-4.6,18,13.5,9.2)
for i,(x,y) in enumerate(holes):
    env['PCB screw '+str(i)]=C(x,y,pcb_z-2,5,2)
    for n,b in env.items():
        if n not in ['S18','LCD metal','LCD rear']:
            assert common(C(x,y,top,5.8,zback-top),b)<.0001,(i,n)
test(parts,env)
# Check that protruding USB bodies and connectors enter through the open seam.
for k in ['S18','Pico','SD','SW1','C6','RV1','FFC socket','L1','Switch']:
    box=env[k].val().BoundingBox()
    sweep=B(box.center.x,box.center.y,seam,box.xlen,box.ylen,box.zmax-seam)
    # Board mounting posts end on top of the board; no overlap of the swept volumes.
    assert common(back,sweep)<.001,k
for y in ports:
    assert common(back,B(bx+51,y,seam,5,10,10))<.001
for i,(x,y,d) in enumerate(joints):
    assert common(back,C(x,y,seam,2.5,D-seam))<.001
    assert common(frame,C(x,y,mid,2.5,bridge))<.001
a=cq.Assembly(name='Compact_R2')
for (key,obj),rgb in zip(parts.items(),[(.19,.27,.32),(.12,.72,.66),(.26,.36,.42)]):
    a.add(obj,name=key,color=cq.Color(*rgb))
    if key=='Back':obj=obj.rotate((0,0,0),(1,0,0),180)
    bounds=obj.val().BoundingBox()
    obj=obj.translate((-bounds.center.x,-bounds.center.y,-bounds.zmin))
    fn=key+'.stl'
    cq.exporters.export(obj,fn,tolerance=.025,angularTolerance=.1)
    m=trimesh.load(fn)
    assert m.is_volume and m.is_watertight and m.is_winding_consistent,key
    print(fn,m.extents,'mm',round(m.volume/1000,2),'cm3')
a.export('S18_Compact_R2.step')
check=cq.importers.importStep('S18_Compact_R2.step')
assert len(check.solids().vals())==3 and all(s.isValid() for s in check.solids().vals())
print('PASS: 3 solids, STEP round trip, STL volumes, S18 NPTH alignment, estimated envelopes and insertion.')
