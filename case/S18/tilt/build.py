"""S18 Tilt R6. Python with CadQuery 2.6.1 and trimesh 5.2.4. Units mm.
Local: X towards USB, Y towards top button, Z rearward. Desk: X right, Y away, Z up.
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
# The display is rotated 180 degrees in its own plane. The face leans away.
angle=8.
sn,cs=math.sin(math.radians(angle)),math.cos(math.radians(angle))
def sole(z):return -21.40+(z-30.)*sn/cs
def stand(obj):
    return (obj.rotate((0,0,0),(1,0,0),-90).rotate((0,0,0),(0,1,0),180)
            .rotate((0,0,0),(1,0,0),-angle).translate((0,20.4*sn,-sole(0)*cs)))
def pad(x,span,pts):
    return cq.Workplane('YZ',origin=(x-span/2,0,0)).polyline(pts).close().extrude(span)
def roundwire(x,y,z,w,h,r):
    return B(x,y,z,w,h,.1,r).faces('<Z').val().outerWire()
def prof(x,y,z,w,h,r,lo,hi,flare=0,bev=0):
    # Rounded window along Z with an independently dimensioned flared mouth.
    if not bev:return B(x,y,lo,w,h,hi-lo,r)
    a=B(x,y,lo,w,h,hi-lo-bev,r)
    b=cq.Solid.makeLoft([roundwire(x,y,hi-bev,w,h,r),
                         roundwire(x,y,hi,w+2*flare,h+2*flare,r+flare)],True)
    return a.union(b)
def side(y,z,w,h,r,lo,hi,flare=0,bev=0,sign=1):
    # Map planar window X,Y,Z to local Y,Z,X.
    cut=prof(0,0,0,w,h,r,lo,hi,flare,bev).rotate((0,0,0),(1,1,1),120).translate((0,y,z))
    return cut if sign==1 else cut.mirror('YZ')
def ybox(x,z,w,h,r,lo,hi,flare=0,bev=0):
    return prof(0,0,0,w,h,r,lo,hi,flare,bev).rotate((0,0,0),(1,0,0),-90).translate((x,0,z))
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
# Open lamp lead gutter. The two screw axes remain in solid material.
front=front.cut(B(-56.0,.05,face,4.4,24.1,mid,.65))
ret=B(0,0,mid,W,H,plate,2.2).cut(B(0,lcd,mid-.1,110.9,30.9,plate+.2,.65))
for sign in [-1,1]:
    for y in (-5.2,6.8):
        ret=ret.union(B(54.55*sign,y,mid,3.2,5,plate,.55))
# Let the lamp lead reach the free zone below the SD daughterboard.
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
# Front pair of short, ramped feet, printable with the window down.
for x in (-44.,44.):
    shoe=pad(x,13.,[(-20.7,.8),(-21.,.8),(sole(5.4),5.4),(sole(12.5),12.5),(-20.7,12.5)])
    front=front.union(shoe)
# Close the U-shaped cutouts. Move the USB shell seam forward at the two ports.
ret=ret.cut(B(60.7,2.4,mid-.1,3.2,34.8,plate+.2))
back=back.union(B(60.25,2.2,mid+.20,1.50,33.8,seam-mid-.1))
# J2 centre at the mean of the two 25.4 and 34.0 drills, Pico at 11.9.
zc,zm=top+1.525,top+2.60
# A 0.58 mm inner lip hides the PCB edge. The larger outside recess accepts
# plug overmoulds. Offset the narrow throat down to allow vertical assembly.
for y,z,width in zip(ports,[zc,zm],[8.85,8.0]):
    lip=side(y,z,15.6,10.60,2.45,58.85,59.60)
    back=back.union(lip)
    back=back.cut(side(y,z,14.2,9.9,2.10,59.43,61.1,.45,.45))
    back=back.cut(side(y-.8,z,width+2.60,4.30,.80,58.7,59.60))
# microSD mouth and rounded central finger relief on the opposite end.
sd_y=by+4.70
sd_z=top+2.54-.80
back=back.cut(side(sd_y,20.25,14.40,5.00,1.15,58.7,61.1,.55,.55,-1))
def axial(x,y,z,r,h):
    return cq.Workplane('XY').add(cq.Solid.makeCylinder(r,h,cq.Vector(x,y,z),cq.Vector(-1,0,0)))
back=back.cut(axial(-59.,sd_y,20.25,4.8,2.3))
back=back.cut(cq.Solid.makeCone(4.8,5.4,.60,cq.Vector(-60.55,sd_y,20.25),cq.Vector(-1,0,0)))
# Recessed legends follow the long axis of the plugs. Stroke 0.50, depth 0.36.
# Explicit outlines keep the printable lettering independent of local fonts.
glyphs={
 '5':[[(2,2.6),(0,2.6),(0,1.05),(1.5,1.05),(1.5,.5),(0,.5),(0,0),(1.68,0),(2,.32),(2,1.23),(1.68,1.55),(.50,1.55),(.50,2.1),(2,2.1)]],
 'V':[[(0,2.6),(.55,2.6),(1,.8),(1.45,2.6),(2,2.6),(1.3,0),(.7,0)]],
 'U':[[(0,2.6),(.5,2.6),(.5,.5),(1.5,.5),(1.5,2.6),(2,2.6),(2,.36),(1.64,0),(.36,0),(0,.36)]],
 'S':[[(2,2.6),(.32,2.6),(0,2.28),(0,1.37),(.32,1.05),(1.5,1.05),(1.5,.5),(0,.5),(0,0),(1.68,0),(2,.32),(2,1.23),(1.68,1.55),(.50,1.55),(.50,2.1),(2,2.1)]],
 'B':[[(0,0),(1.63,0),(2,.37),(2,1.1),(1.8,1.3),(2,1.5),(2,2.23),(1.63,2.6),(0,2.6)],
      [(.50,.50),(1.50,.50),(1.50,1.05),(.50,1.05)],[(.50,1.55),(1.50,1.55),(1.50,2.10),(.50,2.10)]],
 'D':[[(0,0),(1.55,0),(2,.45),(2,2.15),(1.55,2.6),(0,2.6)],
      [(.50,.50),(1.30,.50),(1.50,.7),(1.50,1.9),(1.30,2.10),(.50,2.10)]]}
for sign,cy,legend in [(1,ports[0],'5V'),(1,ports[1],'USB'),(-1,sd_y,'SD')]:
    for i,ch in enumerate(legend):
        c=cy+sign*2.70*(i-(len(legend)-1)/2)
        tool=cq.Workplane('YZ',origin=(sign*60.64,0,0))
        for contour in glyphs[ch]:
            tool=tool.polyline([(c+sign*(u-1),26.30+v) for u,v in contour]).close()
        back=back.cut(tool.extrude(sign*.6))
# Button through the top. Clear the switch shoulders from below; flare the outside.
button_x=bx-34.02
button_z=top+3.50
back=back.cut(ybox(button_x,button_z,8.3,8.0,1.0,18.9,19.88))
back=back.cut(across(button_x,1,button_z,6.5,2.1))
back=back.cut(cq.Solid.makeCone(4.08,3.25,.83,cq.Vector(button_x,21.10,button_z),cq.Vector(0,-1,0)))
# Finger well for the existing slide lever. The radiused lead-in ends above the switch body.
lever_x,lever_y=bx+38.86,by+11.65
rear_well=prof(lever_x,lever_y,0,11.2,8.60,1.8,23.1,28.55,1.75,3.9)
back=back.union(rear_well)
back=back.cut(prof(lever_x,lever_y,0,8.9,6.6,1.15,22.9,30.1,2.5,5.85))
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
# Rear contact pair is integral with the inverter enclosure. Same plane as front feet.
for x in (-44.,44.):
    shoe=pad(x,13.,[(-17.1,D),(sole(D),D),(sole(41.),41.),(-16.8,41.),(-16.8,40.3),(-17.1,40.1)])
    cap=cap.union(shoe)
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
     'L1':B(bx-16.3,by-3.48,top,10,10,5.3),'SW1':B(button_x,16.45,top,6.8,6.2,6.7),
     'Pico':B(bx+24,by-6.1,top,51,21,4.9),'SD':B(bx-56.71,sd_y,top+2.54,19.56,25.4,1.6),
     'FFC socket':B(bx+12,by+14.4,top,23,6.5,2.8),'Switch':B(lever_x,lever_y,top,8.7,4.6,4.1),
     'Lever':B(lever_x,lever_y,top+4.1,2.0,2.4,3.7),
     'SD socket':B(-50.07,sd_y,top+2.54-1.68,15.95,13.85,1.68),
     'SD header':B(-39.7,sd_y,top,2.54,25.4,2.54),
     'J2':B(59.51-3.25,ports[0],top,6.5,8.85,3.05),
     'Micro USB':B(59.80-2.9,ports[1],top+1.0,5.8,8.,3.0),
     'Red button':cq.Workplane('XZ',origin=(button_x,19.55,button_z)).circle(1.88).extrude(-1.05)}
extras={}
for i,y in enumerate(ports):
    extras['USB plug '+str(i)]=side(y,[zc,zm][i],13.5,9.2,1.95,59.5,78.)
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
# Assemble at a slight lateral offset, then shift up and toward the USB openings.
# Swept boxes are conservative for the component models. The posts terminate at top.
board_parts=[(k,obj.val().BoundingBox()) for k,obj in env.items() if k not in ['LCD metal','LCD rear','Inverter']]
dx,dy=-1.25,-1.60
sweep_errors=[]
for k,b in board_parts:
    during=B(b.center.x+dx,b.center.y+dy,12.4,b.xlen,b.ylen,b.zmax-12.4)
    # The broad face of the two button and socket bodies is clear of the tab area.
    shiftx=B(b.center.x+dx*.5,b.center.y+dy,b.zmin,b.xlen-dx,b.ylen,b.zlen)
    shifty=B(b.center.x,b.center.y+dy*.5,b.zmin,b.xlen,b.ylen-dy,b.zlen)
    for phase,bounds in [('insert',during),('USB',shiftx),('up',shifty)]:
        v=common(back,bounds)
        if v>.0001:sweep_errors.append((phase,k,round(v,5)))
print('Sweep checks',sweep_errors)
assert not sweep_errors
print('PASS: assembly sweep with 1.25 mm horizontal and 1.60 mm vertical offset')
# Card travel, both connector overmoulds, button and switch motion.
# DM3AT front face is assumed flush with the outer edge of the daughterboard.
card=B(-59.6+7.50,sd_y,sd_z-.5,15,11,1.)
for delta in (-.9,0,.9):
    cardpath=B(-70.,sd_y,sd_z+delta-.55,24.,11.3,1.1)
    test({'card travel':cardpath},parts)
finger=axial(-58.70,sd_y,20.25,4.,9.0)
test({'eject':finger},parts)
travel=B(lever_x,lever_y,top+4.1,5.4,2.8,4.1)
test({'switch':travel},parts)
push=cq.Workplane('XZ',origin=(button_x,23,button_z)).circle(2.7).extrude(3.0)
test({'button':push},parts)
print('PASS: SD path and 8 mm press gauge, lever travel and button access')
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
a=cq.Assembly(name='Tilt_R6')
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
a.export('S18_Tilt_R6.step')
layout=cq.Assembly(name='S18_layout')
layout.add(a,name='Housing')
# Keep the conservative solid envelopes for insertion checks above. Open the
# socket and separate Pico's USB shell from its parent in the reference STEP.
env['Pico']=env['Pico'].cut(env['Micro USB'])
env['SD socket']=env['SD socket'].cut(B(-52.80,sd_y,sd_z-.58,19.0,11.5,1.16))
env['microSD']=card
env['FFC corridor']=flex
test(env)
swept=B(-52.1-10.1,sd_y,sd_z-.5,15+21.8,11,1.)
test({'SD full stroke':swept},{**parts,**{k:v for k,v in env.items() if k!='microSD'}})
print('PASS: component envelopes and 0.8 mm push to 21 mm withdrawal through socket')
for key,obj in env.items():
    rgb={'S18':(.08,.53,.36),'LCD metal':(.68,.73,.75),'LCD rear':(.13,.43,.37),
         'Inverter':(.96,.56,.16),'microSD':(.99,.32,.10),'Red button':(.93,.16,.10),
         'SD':(.10,.49,.32),'SD socket':(.74,.79,.82),'Pico':(.16,.52,.39),'FFC corridor':(.72,.62,.97)}.get(key,(.23,.29,.36))
    layout.add(stand(obj),name=key.replace(' ','_'),color=cq.Color(*rgb))
layout.export('S18_Layout_R6.step')
for name,n in [('S18_Tilt_R6.step',4),('S18_Layout_R6.step',4+len(env))]:
    check=cq.importers.importStep(name)
    assert len(check.solids().vals())==n and all(s.isValid() for s in check.solids().vals())
    bb=check.val().BoundingBox()
    print(name,'solids',n,'overall W,D,H',*(round(v,3) for v in (bb.xlen,bb.ylen,bb.zlen)))
    assert abs(bb.xlen-W)<.001 and abs(bb.zmin)<.001 and bb.ylen<43.5 and bb.zlen<47
    assert bb.ymin>-.001
for name,obj in parts.items():
    body=stand(obj)
    min_z=body.val().BoundingBox().zmin
    assert min_z>-.0001
    print(name,'clearance above desk (mm)',round(min_z,3))
    if name in ('Bezel','InverterCap'):
        contacts=[f for f in body.faces().vals() if f.BoundingBox().zmax<.00001]
        assert len(contacts)==2 and min(f.Area() for f in contacts)>65
        print('  contact patches',[(round(f.Center().x,1),round(f.Center().y,2),round(f.Area(),1)) for f in contacts])
mass=sum(volume(p) for p in parts.values())
centroid=[round(sum(volume(p)*stand(p).val().Center().toTuple()[i] for p in parts.values())/mass,2) for i in range(3)]
assert 6<centroid[1]<38 and abs(centroid[0])<44.
print('Uniform empty shell centroid',centroid,'mm; tilt',angle,'degrees')
print('PASS')
