# makes one project per scene (blend-100, nested, scene-3d, s-glow without the plug-in) from tools/ae-compare, with a still picture of its own
import json,subprocess,sys,os,re,zlib,struct
B,out,SMALL=sys.argv[1],sys.argv[2],int(sys.argv[3]); out=os.path.abspath(out).replace('\\','/'); os.makedirs(out,exist_ok=True)
def png(path,w,h):
    rows=bytearray()
    for y in range(h):
        rows.append(0); r=bytearray(w*4)
        for x in range(0,w,8):
            c=bytes(((x*255//w),(y*255//h),((x//64+y//64)%2)*200+20,255)); r[x*4:x*4+32]=c*8
        rows+=r[:w*4]
    def chunk(t,d): return struct.pack('>I',len(d))+t+d+struct.pack('>I',zlib.crc32(t+d))
    open(path,'wb').write(b'\x89PNG\r\n\x1a\n'+chunk(b'IHDR',struct.pack('>IIBBBBB',w,h,8,6,0,0,0))+chunk(b'IDAT',zlib.compress(bytes(rows),1))+chunk(b'IEND',b''))
png(out+'/still.png',3840//SMALL,2160//SMALL)
def script(project,src):
    p=subprocess.Popen([B,'mcp','--permission','any-layer','--create',project],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,text=True,encoding='utf-8')
    def ask(i,m,a):
        p.stdin.write(json.dumps({'jsonrpc':'2.0','id':i,'method':m,'params':a})+'\n'); p.stdin.flush()
        for l in p.stdout:
            d=json.loads(l)
            if d.get('id')==i: return d
    ask(1,'initialize',{'protocolVersion':'2024-11-05','capabilities':{},'clientInfo':{'name':'x','version':'1'}}); p.stdin.write('{"jsonrpc":"2.0","method":"notifications/initialized"}\n')
    r=ask(2,'tools/call',{'name':'script_run','arguments':{'source':src}}); p.stdin.close(); p.wait(60); print(project,str(r)[:400],flush=True)
s=open('tools/ae-compare/scenes.js',encoding='utf-8').read()
full=s
s=re.sub(r"movie = app\.project\.importFile\(new ImportOptions\(new File\(FOLDER \+ '/footage\.mov'\)\)\)","movie = null",s)
s=s.replace('HD = [1920, 1080], UHD = [3840, 2160]','HD = [%d, %d], UHD = [%d, %d]'%(1920//SMALL,1080//SMALL,3840//SMALL,2160//SMALL)); s=re.sub(r"(c = app\.project\.items\.addComp\(name, size\[0\], size\[1\], 1, )[^;]*;",r"\g<1>10, 60);",s)
parts=re.split(r"(?m)^(?=    // \d+\. )",s); head=parts[0]; scenes=parts[1:]
print(len(scenes),[x.split('\n')[0] for x in scenes])
for x in scenes:
    m=re.search(r"comp\('([\w-]+)', ",x); name=m.group(1) if m else None
    if 'nested' in x: name='nested'
    if name not in ('blend-100','nested','scene-3d'): continue
    x=x if '}());\n}());' not in x else x
    body=head+x.rstrip()
    if not body.rstrip().endswith('return 1;}());'): body=re.sub(r"\n    return .*$","",body,flags=re.S)+"\n return 1;}());"
    script(out+'/'+name+'.bae','var FOLDER='+json.dumps(out)+';\n'+body)

# all eight scenes in one project, as run.py makes it, with a short movie made here
mv=script(out+'/movie.bae',"var c=app.project.items.addComp('m',%d,%d,1,1,60);c.layers.addSolid([0.2,0.5,0.8],'s',%d,%d,1);var p=c.layer(1).property('ADBE Transform Group').property('ADBE Rotate Z');p.setValueAtTime(0,0);p.setValueAtTime(1,90);1;"%((3840//SMALL,2160//SMALL)*2))
r=subprocess.run([B,'render',out+'/movie.bae','--comp','m','--frames','0-59','-f','mov-animation','-o',out+'/footage.mov'],capture_output=True,text=True,errors='ignore'); print('movie',r.returncode,r.stderr[-300:],os.path.exists(out+'/footage.mov'))
full=full.replace('HD = [1920, 1080], UHD = [3840, 2160]','HD = [%d, %d], UHD = [%d, %d]'%(1920//SMALL,1080//SMALL,3840//SMALL,2160//SMALL))
script(out+'/all.bae','var FOLDER='+json.dumps(out)+';\n'+full)
