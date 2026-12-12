"""Photo-fit enclosure. Run with cadquery 2.6.1 and trimesh 5.2.4. Units mm."""
from pathlib import Path
import os
import cadquery as cq
import trimesh
os.chdir(Path(__file__).resolve().parent)
# Looking at the display with inverter above it. +Z points toward rear lid.
W,H,D=136,64,34
wall,face,lid=2.4,2.0,2.4
lcd_w,lcd_h=110,30
cy=-5
window_w,window_h,window_offset=102,26,-0.6
clearance=0.65
usb_lo,usb_hi,usb_z=-25,9,10
boss_x,boss_y,pilot=47,26.8,2.5
depth=D-lid
def block(w,h,z,t,x=0,y=0,r=0):
    a=cq.Workplane('XY',origin=(x,y,z)).rect(w,h).extrude(t)
    return a.edges('|Z').fillet(r) if r else a
def cyl(x,y,z,r,t):
    return cq.Workplane('XY',origin=(x,y,z)).circle(r).extrude(t)
def bezel(t):
    a=block(W,H,0,t,r=6).cut(block(window_w,window_h,-1,t+2,0,cy+window_offset,1))
    a=a.faces('<Z').edges().chamfer(0.55)
    # Discontinuous guides leave cable paths open on both sides and at the top.
    for s in [-1,1]:
        a=a.union(block(2,9,t-.1,3.1,s*(lcd_w/2+clearance+1),cy,0.65))
        a=a.union(block(18,2,t-.1,3.1,s*24,cy-lcd_h/2-clearance-1,.65))
    return a
body=bezel(face)
rim=block(W,H,face-.1,depth-face+.1,r=6).cut(block(W-2*wall,H-2*wall,face-.2,depth,r=6-wall))
port=block(14,usb_hi-usb_lo,usb_z,depth,W/2,(usb_lo+usb_hi)/2)
body=body.union(rim.cut(port))
back=block(W,H,depth,lid,r=6).faces('>Z').edges().chamfer(.6)
for x in [-boss_x,boss_x]:
    for y in [-boss_y,boss_y]:
        body=body.union(cyl(x,y,face-.1,4.1,depth-face+.1)).cut(cyl(x,y,depth-12,pilot/2,13))
        back=back.cut(cyl(x,y,depth-1,1.75,lid+2))
# Low-cost gauge reproduces window, guides and actual USB edge relative to LCD.
test=bezel(1.2).union(block(wall,52,1,depth-.8-1,W/2-wall/2,0).cut(port.translate((0,0,-.8))))
assert body.intersect(back).val().Volume()<1e-6
asm=cq.Assembly(name='photo_v1')
for name,p in [('front',body),('lid',back),('check',test)]:
    assert p.val().isValid() and len(p.solids().vals())==1
    if name!='check': asm.add(p,name=name)
    printpart=p if name!='lid' else p.rotate((0,0,0),(1,0,0),180).translate((0,0,D))
    cq.exporters.export(printpart,name+'.stl',tolerance=.03,angularTolerance=.1)
    mesh=trimesh.load(name+'.stl')
    print(name,mesh.extents,mesh.volume,mesh.is_volume)
    assert mesh.is_volume
asm.export('enclosure.step')
s=cq.importers.importStep('enclosure.step')
assert len(s.solids().vals())==2 and all(v.isValid() for v in s.solids().vals())
