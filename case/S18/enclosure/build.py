"""S18 enclosure, millimetres. Run with cadquery 2.6.1, trimesh 5.2.4 and numpy.
Origin on printed front face, x right, y up as in rear photograph, z toward rear.
No CAD of electronics is needed to regenerate printable parts.
"""
from pathlib import Path
import math, os, json
import cadquery as cq
import trimesh
import numpy as np

HERE=Path(__file__).resolve().parent
os.chdir(HERE)
out=Path('STL')
out.mkdir(exist_ok=True)
W,H,CY=132,68,-4
D,WALL,FACE,LID=38,2.4,2.4,2.4
Z=D-LID
# PCB location relative to LCD. The 4 XY points are from the S18 NPTH, rotated 180 deg.
BX=9.5
spacer=14.
PB=Z-spacer-1.6
holes=[(BX+x-50,18-y) for x,y in [(8,4),(80,4.5),(4,32),(34,32)]]
fix=[(s*59.7,y) for s in (-1,1) for y in (-31.6,23.6)]
clamps=[(s*59.1,y) for s in (-1,1) for y in (-8.4,8.4)]
ic=[(-40,-19.35),(40,-19.35)]
# Board-edge entrances, through wall and lid tongues, all open toward print bed's opposite side.
ports=[(11.70,15.0),(-6.10,15.0)]
pilot=2.1
clear=3.0
seat=FACE+10.0
rail=FACE+10.6
inv=-28.7
def B(x,y,z,a,b,h,r=0):
    p=cq.Workplane('XY',origin=(x,y,z)).rect(a,b).extrude(h)
    return p.edges('|Z').fillet(r) if r else p
def C(x,y,z,d,h):
    return cq.Workplane('XY',origin=(x,y,z)).circle(d/2).extrude(h)
def boss(p,x,y,z,d,drill=8.5):
    return p.union(C(x,y,FACE-.1,d,z-FACE+.1)).cut(C(x,y,z-drill,pilot,drill+.2))
def U(p,a):
    for q in a:p=p.union(q)
    return p
def Q(p,a):
    for q in a:p=p.cut(q)
    return p
# LCD back view reverses the vertical direction relative to front. Front window lower by 1.7.
tray=B(0,CY,0,W,H,Z,6).cut(B(0,CY,FACE,W-2*WALL,H-2*WALL,Z,6-WALL))
tray=tray.cut(B(0,1.7,-.2,99,25,FACE+1,1)).faces('<Z').edges().chamfer(.65)
back=B(0,CY,Z,W,H,LID,6).faces('>Z').edges().chamfer(.55)
for x,y in fix:
    tray=boss(tray,x,y,Z,8.6,10)
    back=back.cut(C(x,y,Z-.2,clear,LID+1))
for x,y in holes:back=back.cut(C(x,y,Z-.2,clear,LID+1))
# Separate receiver posts and small fences, leaving wire exits free.
for x,y in clamps:tray=boss(tray,x,y,seat,7,8.2)
for s in (-1,1):
    for y in [-16.55,16.55]:
        tray=tray.union(B(34*s,y,FACE-.1,19,2,4.6,.65))
    tray=tray.union(B(s*56.55,0,FACE-.1,2,6,4.6,.55))
# End caps seat on rigid bosses. Two separate toes overlap metal at each end.
def clip(s):
    a=B(s*59.1,0,seat,6.9,23.6,2.6,1.35)
    for y in [-8.4,8.4]:
        a=a.union(B(s*55.8,y,seat,5.6,5.6,2.6,.75))
        a=a.cut(C(s*59.1,y,seat-.1,clear,3))
    return a
left,right=clip(-1),clip(1)
# Enclosed, open-ended channel with shallow end stops at the base. Wires leave through centre gaps.
for s in [-1,1]:
    tray=tray.union(B(0,inv+s*5.6,FACE-.1,97.6,1.8,rail-FACE+.1))
    for k in [-1,1]:
        tray=tray.union(B(s*48.75,inv+k*3.9,FACE-.1,1.7,1.9,1.6))
cap=B(0,inv,rail,99,12.6,2.4,1)
for x,y in ic:
    tray=boss(tray,x,y,rail,6.8)
    cap=cap.union(B(x,-20.6,rail,7.4,9.2,2.4,1.2)).cut(C(x,y,rail-.1,clear,3))
# Allow rearward insertion of all overhanging connectors. Each tongue has 0.35 side play.
for y,w in ports:
    tray=tray.cut(B(65,y,PB-1.6,6,w,25))
    back=back.union(B(64.8,y,PB+9.6,2.4,w-.7,Z-(PB+9.6)+.1))
# Recessed red tact switch. Closed SD side keeps the lamp cables inside.
tray=tray.cut(B(BX-34.02,29,PB+1,8.6,6,23))
back=back.union(B(BX-34.02,28.8,PB+8.8,7.9,2.4,Z-(PB+8.8)+.1))
# Access to slide switch above JP1.
back=back.cut(B(BX+38.86,11.65,Z-.2,11.6,6.6,LID+.5,1.2))
# Positioning ridges align the cover without trapping the port tongues.
for x in [-22,26]:
    for y in [-34.35,26.35]:back=back.union(B(x,y,Z-1.8,18,1.7,1.9,.4))
def post(x,y):
    return C(x,y,PB+1.6,6,spacer).cut(C(x,y,PB+1.5,pilot,spacer+.2))
assy={'Front':tray,'Rear':back,'LCD_L':left,'LCD_R':right,'Inverter_cover':cap}
for i,(x,y) in enumerate(holes,1):assy['Pillar_'+str(i)]=post(x,y)
def collision(p,q):
    a,b=p.val().BoundingBox(),q.val().BoundingBox()
    for u in 'xyz':
        if min(getattr(a,u+'max'),getattr(b,u+'max'))-max(getattr(a,u+'min'),getattr(b,u+'min')) < 1e-5:return 0.
    return sum(s.Volume() for s in p.intersect(q).solids().vals())
def valid(a):
    for key,obj in a.items():
        assert obj.val().isValid() and len(obj.solids().vals())==1,key
        print(key,round(obj.val().Volume(),1),flush=True)
def test(left,right=None):
    for i,(name,a) in enumerate(left.items()):
        for n,b in (list(left.items())[i+1:] if right is None else right.items()):
            v=collision(a,b)
            if v>1e-5:raise ValueError((name,n,v))
valid(assy)
test(assy)
# Rigid envelopes only. Component positions from front Gerber, heights / cable sweeps estimated.
board=B(BX,0,PB,100,36,1.6)
for x,y in holes:board=board.cut(C(x,y,PB-.1,3.2,2))
board=board.cut(B(BX+2.5,-6.1,PB-.1,10,14.8,2,.5))
p=PB+1.6
env={'S18':board,'LCD_metal':B(0,0,FACE,110,30,9),
     'LCD_module_PCB':B(0,0,FACE+9,105,28,3),'Inverter':B(0,inv,FACE+.4,95,8,8.5),
     'C6':B(BX-26.41,-6.4,p,8.5,13,9.5),'RV1':B(BX-43.3,.55,p,6.5,7.5,8),
     'L1':B(BX-16.3,-3.48,p,10,10,5.3),'SW1':B(BX-34.02,15.8,p,7.4,8,7),
     'Pico':B(BX+24,-6.1,p,51,21,4.9),'SD':B(BX-56.71,4.7,p,19.56,25.4,9),
     'FFC_socket':B(BX+12,14.4,p,23,6.5,2.8),'indicator':B(BX+38.86,11.65,p,8.5,5.6,6),
     'FFC_turn':B(BX+12,-20.25,PB-6.8,20.4,3.1,17.8)}
for i,(y,w) in enumerate(ports):
    env['plug_'+str(i)]=B(BX+60,y,p+(2 if i==0 else 3)-4.6,18,13.5,9.2)
for i,(x,y) in enumerate(holes):
    env['head'+str(i)]=C(x,y,PB-2.1,5,2.1)
test(assy,env)
# Hole axes and size checks against the actual board STEP included in this project.
path=Path('S18.step') if Path('S18.step').is_file() else Path('../S18.step')
original=cq.importers.importStep(str(path)).translate((BX-50,18,PB))
assert abs(collision(original,board)-original.val().Volume())<.001
assert abs(board.val().Volume()-original.val().Volume())<.001
test(assy,{'S18_STEP':original})
col={'Front':(.19,.29,.4),'Rear':(.29,.4,.53),'LCD':(.09,.72,.66),'Inverter':(.98,.64,.22),'Pillar':(.98,.66,.28)}
a=cq.Assembly(name='S18_R1')
for key,obj in assy.items():
    a.add(obj,name=key,color=cq.Color(*col[key.split('_')[0]]))
a.export('S18_R1.step')
assert len(cq.importers.importStep('S18_R1.step').solids().vals())==len(assy)
for key,obj in list(assy.items())[:6]:
    if key=='Rear':obj=obj.rotate((0,0,0),(1,0,0),180)
    if key.startswith('Pillar'):key='Pillar_print_4'
    box=obj.val().BoundingBox()
    obj=obj.translate((-box.center.x,-box.center.y,-box.zmin))
    fn=out/(key+'.stl')
    cq.exporters.export(obj,str(fn),tolerance=.035,angularTolerance=.12)
    m=trimesh.load(fn)
    assert m.is_volume and m.is_watertight and m.is_winding_consistent,key
    print(fn,m.extents,flush=True)
print('PASS: CAD solids, STEP round trip, rigid envelope interferences, mounting coordinates, STL volumes.')
# Optional fit samples. The LCD sample preserves clamp bosses, window and stops.
# USB slice includes two actual pilot holes and the full wall depth, fits the final rear part.
check=Path('FIT_ONLY')
check.mkdir(exist_ok=True)
mask=U(B(0,0,-1,109,35.6,16),[B(s*56,0,-1,13.8,26,16) for s in [-1,1]])
screen=tray.intersect(mask)
# Omit inverter support bosses from the coupon by cropping the upper middle edge.
screen=screen.cut(B(0,-22.875,7,103,14.45,14))
# Retain only the window rim and the vertical fences that weren't at the cropped edge.
plug=tray.intersect(B(60.5,-4,-1,11,68,40))
samples={'LCD_fit':screen,'USB_fit':plug}
valid(samples)
for key,obj in samples.items():
    fn=check/(key+'.stl')
    center=obj.val().BoundingBox().center
    cq.exporters.export(obj.translate((-center.x,-center.y,0)),str(fn),tolerance=.035,angularTolerance=.12)
    m=trimesh.load(fn)
    print(fn,m.extents,m.volume,flush=True)
    assert m.is_volume and m.is_watertight and m.is_winding_consistent,key
