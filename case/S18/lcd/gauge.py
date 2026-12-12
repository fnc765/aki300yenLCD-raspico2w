import cadquery as cq, trimesh, ezdxf
from pathlib import Path
import os
os.chdir(Path(__file__).resolve().parent)
# Front view of 7de2 photo, +Y upward. Bottom edge is narrow.
w,h=110,30
opening=(99,25)
dy=-1.7
d=ezdxf.new("R2010",units=4)
m=d.modelspace()
for name,x,y,offset,c in [('LCD_NOMINAL',w,h,0,7),('VISIBLE_ESTIMATE',96,23,-1.9,3),('TEST_OPENING',*opening,dy,1)]:
 d.layers.add(name,color=c)
 m.add_lwpolyline([(i*x/2,j*y/2+offset) for i,j in [(-1,-1),(1,-1),(1,1),(-1,1)]],close=True,dxfattribs={'layer':name})
d.set_modelspace_vport(50,center=(0,0))
d.saveas('lcd-reference.dxf')
assert not ezdxf.readfile('lcd-reference.dxf').audit().errors
part=cq.Workplane('XY').rect(114,34).extrude(1.2).edges('|Z').fillet(1.5)
part=part.cut(cq.Workplane('XY').center(0,dy).rect(*opening).extrude(2))
# Partial stops. Nominal cavity 110.8 x 30.8. No clamping.
for s in (-1,1):
 for x,y,a,b in [(s*56.1,0,1.4,7),(s*32,16.1,12,1.4),(s*32,-16.1,12,1.4)]:
  part=part.union(cq.Workplane('XY').center(x,y).rect(a,b).extrude(3.2))
assert part.val().isValid() and len(part.solids().vals())==1
cq.exporters.export(part,'lcd-test.stl')
cq.exporters.export(part,'lcd-test.step')
assert cq.importers.importStep('lcd-test.step').val().isValid()
mesh=trimesh.load('lcd-test.stl')
assert mesh.is_volume
print(mesh.extents,mesh.volume)
