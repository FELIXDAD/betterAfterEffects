import os,subprocess as sp,sys,time,json
from pathlib import Path
out=Path.cwd()/"preview"
out.mkdir()
sys.argv=[sys.argv[0],"ci",sys.argv[0]]
os.environ.update(HOME=str(out/"home"),BAE_HOME=str(out/"data"),BETTER_TOUR=str(out/"event"),BETTER_WIDE="1",RUST_BACKTRACE="1")
for k in ["HOME","BAE_HOME"]:Path(os.environ[k]).mkdir()
from transfer_window import send,inspect,click
from editor_window import label,grade_nodes,open_face
def view(n):return inspect()
def snap(n):
 time.sleep(.8)
 f=out/"event.capture.png"
 send("capture",.2)
 for _ in range(60):
  if f.is_file():
   f.rename(out/(n+".png"))
   return
  time.sleep(.08)
 raise RuntimeError("no image")
def keys():
 def drag(x,y,u,v):
  for name,a,b in [("move",x,y),("down",x,y),("move",u,v),("up",u,v)]:
   send(f"{name} {round(a)} {round(b)}",.32)
 def number(n):
  return next(((x,y) for t,x,y in inspect()["labels"] if x>1120 and 80<y<430 and t==n),None)
 open_face(5,"leonardo_color")
 initial=grade_nodes()
 send("Alt+S",.6)
 x,y=label(inspect(),"Lift","暗部",below=510)
 before=grade_nodes()
 drag(x,y+68,x+100,y+68)
 moved=grade_nodes()
 assert len(before)==len(initial)+1 and before!=moved
 for key in ["Shift+Home","Cmd+Home"]:
  send(key,.5)
  reset=grade_nodes()
  print(key,len(reset),reset==before,reset==moved)
  send("Cmd+Z",.5)
  print("undo",grade_nodes()==moved)
 snap("start")
 a=number("01");b=number("02")
 print("NODE",a,b)
 if a and b:
  x,y=a
  drag(x-22,y-20,x-21,y-20)
  print("one point",number("01"))
  send("Cmd+Z",.45)
  drag(x-22,y-20,x-2,y+22)
  print("drag",number("01"))
  snap("drag")
  send("Cmd+Z",.45)
  print("undo",number("01"))
  for pos,n in [(a,"wire1"),(b,"wire2")]:
   x,y=pos
   drag(x+15,y-26,1714,y-26)
   snap(n)
  from PIL import Image,ImageChops
  def crop(name):
   im=Image.open(out/(name+".png")).convert("RGB")
   z=im.width/1728
   return im.crop(tuple(round(j*z) for j in (620,120,1100,375)))
  for n in ("wire1","wire2"):
   print(n,ImageChops.difference(crop("start"),crop(n)).getbbox())
 for key in ["Cmd+F","Escape","Cmd+F"]:
  send(key,.6)
  print(key,len(inspect()["labels"]))
 view("after")
 print("KEY END")

failed=False
with open(out/"log","wb") as file:
 app=sp.Popen(["./target/debug/better"],stdout=file,stderr=sp.STDOUT)
try:
 time.sleep(5)
 try: keys()
 except Exception:
  import traceback;traceback.print_exc();failed=True
 def draw():
  open_face(2,"draw")
  send("open "+str(Path.cwd()/"crates/bae-interop-ai/tests/data/illustrator/basic.ai"),2.5)
  send("L",.65)
  for event in ["move 492 299","down 492 299","move 901 648","up 901 648","move 1100 754"]:
   send(event,.46)
  st=view("art")
  print("ART",st["workspace"],[t for t in st["labels"] if t[2]>969][:10],flush=True)
  snap("art")
 def photo():
  open_face(4,"photo")
  file=out/"Study.psd"
  sp.run([sys.executable,str(Path(sys.argv[2]).parent/"psFixture.py"),str(file),"1920","1080"],check=True)
  send("open "+str(file),3.7)
  send("G",.7)
  st=view("photo")
  print("PHOTO",st["workspace"],[t for t in st["labels"] if t[2]>638 and t[1]>1385][:15],flush=True)
  snap("photo")
 for inspect_face in [draw,photo]:
  try:inspect_face()
  except Exception:
   import traceback; traceback.print_exc(); failed=True

finally:
 app.terminate()
 app.wait(timeout=15)
 if failed:
  print((out/"log").read_text(errors="replace")[-1700:])
  sys.exit(1)
