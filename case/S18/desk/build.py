"""Desk R3. mm, X right Y away from viewer Z up. CAD origin on desk at nose.
Local panel coordinates: right, down, rearward. FDM parts are exported bed side down.
"""
from pathlib import Path
import os, math
import cadquery as cq
import trimesh

os.chdir(Path(__file__).resolve().parent)
W,H,L=122.,34.4,78.
sill,face,depth=.3,1.6,14.6
floor=2.
angle=12.
sn,cs=math.sin(math.radians(angle)),math.cos(math.radians(angle))
yc,zc=sn*H/2,sill+cs*H/2+depth*sn
nose=depth*cs
crown=nose+sn*H
peak=sill+cs*H
tail=20.8
slope=(peak-tail)/(L-crown)
def roof(y):return peak-(y-crown)*slope
def tilt(p):
    return p.rotate((0,0,0),(1,0,0),-90-angle).translate((0,yc,zc))
def unmount(p):
    return p.translate((0,-yc,-zc)).rotate((0,0,0),(1,0,0),90+angle)
def B(x,y,z,a,b,h,r=0):
    p=cq.Workplane('XY',origin=(x,y,z)).rect(a,b).extrude(h)
    return p.edges('|Z').fillet(r) if r else p
def C(x,y,z,d,h):
    return cq.Workplane('XY',origin=(x,y,z)).circle(d/2).extrude(h)
def side(x,y,z,d,h):
    return cq.Workplane('YZ',origin=(x,y,z)).circle(d/2).extrude(h)
def prism(width,pts):
    return cq.Workplane('YZ',origin=(-width/2,0,0)).polyline(pts).close().extrude(width)
tap,through=2.1,2.95
# Window offset follows the panel photo: wider metal edge at the top.
bezel=B(0,0,0,W,H,depth,2.1).cut(B(0,0,face,111,31,depth,.5))
bezel=bezel.cut(B(0,1.7,-.2,99,25,3,.95)).faces('<Z').edges().chamfer(.55)
# Lead space down the left end of the metal frame. The notch opens to the base.
bezel=bezel.cut(B(-56.25,12.7,face,4.4,5.6,depth))
panel_screws=[(s*58.,v) for s in (-1,1) for v in (-9.0,6.3)]
for x,v in panel_screws:
    bezel=bezel.cut(C(x,v,-.1,through,depth+.2))
    bezel=bezel.cut(cq.Solid.makeCone(2.80,through/2,2.80-through/2,cq.Vector(x,v,-.1)))
# Open-back hood, locally flat LCD support plate, planar roof.
hood=prism(W,[(nose,sill),(crown,peak),(L,tail),(L,floor),(nose+.9,floor),(nose+.9,sill)])
# front inner surface at panel depth+2.0, roof inner surface 2.0 below outer.
k=math.tan(math.radians(angle))
p0=nose+2/cs
iy=(p0+k*(peak+slope*crown-2-sill))/(1+k*slope)
hood=hood.cut(prism(W-3.6,[(p0-k,sill-1),(iy,roof(iy)-2),(L+1,roof(L+1)-2),(L+1,sill-1)]))
# Bezel bolts into four solid bosses on the hood.
for x,v in panel_screws:
    boss=tilt(C(x,v,depth,5.7,8))
    hood=hood.union(boss).cut(tilt(C(x,v,depth-.1,tap,7.0)))
hood=hood.cut(tilt(B(18,-7.6,depth-.25,32,12.2,4,1.2)))
hood=hood.cut(tilt(B(-53,15.1,depth-.25,10.4,10.6,5,.8)))
# Recess the base behind the bezel and retain a short lip on the front support.
toe=nose+1.15
base=B(0,(toe+L)/2,0,W,L-toe,floor)
# Rear wall is part of the tray. Leave clearances for the hood.
base=base.union(prism(117.8,[(75.9,1.9),(75.9,roof(75.9)-2.35),(78,tail-2.35),(78,1.9)]))
# Inverter 95 x 8 x 8.5, horizontal leads. Two long rails, end stops, separate lid.
inv=26.55
coverz=12.3
for q in (-1,1):
    base=base.union(B(0,inv+5.32*q,1.9,96.2,1.4,coverz-1.9))
    for s in (-1,1):
        base=base.union(B(s*48.7,inv+3.8*q,1.95,1.55,1.8,1.45))
cap=B(0,inv,coverz,97.,12,1.6,.75)
for s in [-1,1]:
    x=s*50.45
    base=base.union(C(x,30.5,1.9,5,coverz-1.9)).cut(C(x,30.5,5.5,tap,7.4))
    cap=cap.union(B(s*49.2,30.4,coverz,7.9,5.8,1.6,1)).cut(C(x,30.5,12,through,3))
# Mount the populated PCB component side up. Positive local board Y points to rear.
bx,by=8.5,52.8
pcb_z=5.2
top=pcb_z+1.6
holes=[(bx+x-50,by+18-y) for x,y in ((8,4),(80,4.5),(4,32),(34,32))]
for x,y in holes:
    base=base.union(C(x,y,1.9,5.8,pcb_z-1.9)).cut(C(x,y,.8,tap,5))
# Side fasteners enter pillars on the tray. Keep the connector side of the lamp unobstructed.
for s in (-1,1):
    for y,z in [(30.55,6.3),(74.65,9)]:
        base=base.union(B(s*56.1,y,1.9,5.6,5.6,z+1.1))
        base=base.cut(side(s*56.1-3.4,y,z,tap,6.8))
        hood=hood.cut(side(s*60.1-2.3,y,z,through,4.6))
# USB slots open toward the desk to allow assembly. Keep an uninterrupted wall at the HV end.
for y in [by+11.70,by-6.10]:
    hood=hood.cut(B(60,y,1.8,5,14.8,13,.65))
# SW1 is at rear. Opening for the slide switch in the sloping top.
base=base.cut(B(bx-34.02,77.5,5.8,8.6,6,8))
hood=hood.cut(B(bx+38.86,by+11.65,17,11,6.4,15,.8))
# Check the actual assembled solids. The front support plane must be flush with the bezel.
parts={'Bezel':tilt(bezel),'Hood':hood,'Base':base,'InverterCover':cap}
def volume(p):return sum(s.Volume() for s in p.solids().vals())
def common(p,q):
    a,b=p.val().BoundingBox(),q.val().BoundingBox()
    for u in 'xyz':
        if min(getattr(a,u+'max'),getattr(b,u+'max'))-max(getattr(a,u+'min'),getattr(b,u+'min')) < 1e-5:return 0.
    return volume(p.intersect(q))
errors=[]
def test(items,others=None):
    for i,(name,a) in enumerate(items.items()):
        for n,b in (list(items.items())[i+1:] if others is None else others.items()):
            v=common(a,b)
            if v>1e-5:errors.append((name,n,v))
for name,p in parts.items():
    print(name,'solid count',len(p.solids().vals()),'valid',p.val().isValid(),'mm3',round(volume(p),2),flush=True)
assert abs(unmount(hood).val().BoundingBox().zmin-depth)<.00001
# Probe a strip away from the bosses so that a gap hidden by a screw boss is detected.
joint=tilt(B(0,16.3,depth,70,1,.2))
assert abs(common(hood,joint)-volume(joint))<1e-5
assert abs(common(parts['Bezel'],tilt(B(0,16.3,depth-.2,70,1,.2)))-volume(joint))<1e-5
print('Flush mating strip verified')
test(parts)
print('case intersections',errors,flush=True)
pcb=cq.importers.importStep('S18.step').translate((bx-50,by+18,pcb_z))
proxy=B(bx,by,pcb_z,100,36,1.6)
for x,y in holes:proxy=proxy.cut(C(x,y,pcb_z-.1,3.2,2))
proxy=proxy.cut(B(bx+2.5,by-6.1,pcb_z-.1,10,14.8,2,.5))
assert abs(common(proxy,pcb)-volume(pcb))<.001 and abs(volume(pcb)-volume(proxy))<.001
env={'LCD':tilt(B(0,0,face,110,30,9)),'LCD rear':tilt(B(0,0,face+9,105,28,3)),
     'Inverter':B(0,inv,2.35,95,8,8.5),'S18':pcb,
     'C6':B(bx-26.41,by-6.4,top,8.5,13,9.5),'RV1':B(bx-43.3,by+.55,top,6.5,7.5,8),
     'L1':B(bx-16.3,by-3.48,top,10,10,5.3),'SW1':B(bx-34.02,by+15.8,top,7.4,8,7),
     'Pico':B(bx+24,by-6.1,top,51,21,4.9),'SD':B(bx-56.71,by+4.7,top,19.56,25.4,9),
     'FFC socket':B(bx+12,by+14.4,top,23,6.5,2.8),'Switch':B(bx+38.86,by+11.65,top,8.5,5.6,6)}
for i,y in enumerate([by+11.7,by-6.1]):
    env['plug'+str(i)]=B(bx+60,y,top+(2 if i==0 else 3)-4.6,18,13.5,9.2)
for i,(x,y) in enumerate(holes):env['head'+str(i)]=C(x,y,top,5,2)
# Space for a 20 mm ribbon along one proposed path, not a required cut length.
route=[(19,25.6),(24.5,25.4),(31,24),(47,18.6),(55,14.9),(58,12.9),
       (60.25,10.2),(62,8.9),(63.9,8.6)]
flex=prism(20,[(y,z+.5) for y,z in route]+[(y,z-.5) for y,z in route[::-1]]).translate((bx+12,0,0))
print('Illustrative exposed FFC path in mm, excluding both terminations',
      round(sum(math.dist(a,b) for a,b in zip(route,route[1:])),2))
test({'FFC corridor':flex},env)
env['FFC corridor']=flex
test(parts,env)
print('checked envelopes',errors,flush=True)
assert not errors
assert all(len(p.solids().vals())==1 and p.val().isValid() for p in parts.values())
# Export as-mounted assembly and one mesh per part in print orientation.
ass=cq.Assembly(name='S18_Desk_R3')
for (key,obj),rgb in zip(parts.items(),[(.86,.87,.81),(.3,.37,.42),(.07,.52,.49),(.19,.69,.65)]):
    ass.add(obj,name=key,color=cq.Color(*rgb))
    if key in ['Bezel','Hood']:obj=unmount(obj)
    bounds=obj.val().BoundingBox()
    obj=obj.translate((-bounds.center.x,-bounds.center.y,-bounds.zmin))
    fn=key+'.stl'
    cq.exporters.export(obj,fn,tolerance=.025,angularTolerance=.1)
    m=trimesh.load(fn)
    assert m.is_volume and m.is_watertight and m.is_winding_consistent,key
    print(fn,m.extents,round(m.volume/1000,2),'cm3')
ass.export('S18_Desk_R3.step')
# A secondary, assembled file makes the assumptions inspectable in a STEP viewer.
layout=cq.Assembly(name='S18_Desk_layout')
layout.add(ass,name='shell')
for key,obj in env.items():
    if key.startswith(('head','plug')):continue
    rgb={'S18':(.08,.5,.36),'LCD':(.68,.73,.75),'LCD rear':(.13,.43,.37),
         'Inverter':(.96,.56,.16),'FFC corridor':(.57,.73,.92)}.get(key,(.23,.29,.36))
    layout.add(obj,name=key.replace(' ','_'),color=cq.Color(*rgb))
layout.export('S18_Layout_R3.step')
layout_check=cq.importers.importStep('S18_Layout_R3.step')
assert len(layout_check.solids().vals())==4+sum(not k.startswith(('head','plug')) for k in env)
assert all(s.isValid() for s in layout_check.solids().vals())
check=cq.importers.importStep('S18_Desk_R3.step')
assert len(check.solids().vals())==4 and all(s.isValid() for s in check.solids().vals())
bounds=check.val().BoundingBox()
print('External STEP', *(round(u,3) for u in (bounds.xlen,bounds.ylen,bounds.zlen)), 'mm. Panel',W,H,'mm.')
weight=sum(volume(obj) for obj in parts.values())
cog=[round(sum(volume(obj)*obj.val().Center().toTuple()[i] for obj in parts.values())/weight,2) for i in range(3)]
print('Uniform unpopulated case center of volume (mm)',cog)
assert abs(cog[0])<W/2 and toe<cog[1]<L
print('Support interval Y (mm)',round(toe,3),L)
print('Projected height decrease vs R2',round((1-bounds.zlen/49)*100,1),'percent')
print('Area change vs R2',round((1-H/49)*100,1),'percent')
print('PASS')
