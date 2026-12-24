"""A Photoshop file with a layer for each layer style AE's scripts cannot set: gradients (overlay, outer and inner glow,
stroke), a pattern, Blend If.  build_psd_styles.py <out.psd>"""
import struct, sys, zlib
W,H=120,80
u32=lambda v: struct.pack('>I',v); i32=lambda v: struct.pack('>i',v); u16=lambda v: struct.pack('>H',v)
key=lambda k: u32(0)+k.encode() if len(k)==4 else u32(len(k))+k.encode()
uni=lambda s: u32(len(s)+1)+(s+'\0').encode('utf-16-be')
def val(v):
    t,x=v
    if t=='bool': return b'bool'+bytes([x])
    if t=='long': return b'long'+i32(x)
    if t=='doub': return b'doub'+struct.pack('>d',x)
    if t[0]=='#': return b'UntF'+t.encode()+struct.pack('>d',x)
    if t=='TEXT': return b'TEXT'+uni(x)
    if t=='enum': return b'enum'+key(x[0])+key(x[1])
    if t=='VlLs': return b'VlLs'+u32(len(x))+b''.join(map(val,x))
    if t=='Objc': return b'Objc'+desc(*x)
    raise ValueError(t)
def desc(cls,items): return uni('')+key(cls)+u32(len(items))+b''.join(key(k)+val(v) for k,v in items)
B=lambda x:('bool',x); P=lambda x:('#Prc',x); A=lambda x:('#Ang',x); X=lambda x:('#Pxl',x); E=lambda a,b:('enum',(a,b)); O=lambda c,i:('Objc',(c,i))
rgb=lambda r,g,b: O('RGBC',[('Rd  ',('doub',r)),('Grn ',('doub',g)),('Bl  ',('doub',b))])
def grad(colors,alphas):
    return O('Grdn',[('Nm  ',('TEXT','mine')),('GrdF',E('GrdF','CstS')),('Intr',('doub',4096.)),
      ('Clrs',('VlLs',[O('Clrt',[('Clr ',rgb(*c)),('Type',E('Clry','UsrS')),('Lctn',('long',l)),('Mdpn',('long',m))]) for l,m,c in colors])),
      ('Trns',('VlLs',[O('TrnS',[('Opct',P(o)),('Lctn',('long',l)),('Mdpn',('long',m))]) for l,m,o in alphas]))])
G=grad([(0,50,(230,30,20)),(1500,30,(40,200,60)),(4096,50,(20,40,240))],[(0,50,100.),(2600,65,40.),(4096,50,90.)])
G2=grad([(0,50,(255,255,0)),(4096,50,(255,0,128))],[(0,50,100.),(4096,50,0.)])
on=[('enab',B(1)),('present',B(1)),('showInDialog',B(1))]
curve=O('ShpC',[('Nm  ',('TEXT','Linear')),('Crv ',('VlLs',[O('CrPt',[('Hrzn',('doub',v)),('Vrtc',('doub',v))]) for v in(0.,255.)]))])
glow=lambda extra:on+[('Md  ',E('BlnM','Nrml')),('Opct',P(80.)),('Grad',G),('GlwT',E('BETE','SfBL')),('Ckmt',P(10.)),('blur',X(12.)),('Nose',P(0.)),('ShdN',P(0.)),('AntA',B(0)),('TrnS',curve),('Inpr',P(50.))]+extra
styles={
 'gradient overlay':[('GrFl',O('GrFl',on+[('Md  ',E('BlnM','Nrml')),('Opct',P(100.)),('Grad',G),('Angl',A(30.)),('Type',E('GrdT','Lnr ')),('Rvrs',B(0)),('Dthr',B(0)),('Algn',B(1)),('Scl ',P(80.)),('Ofst',O('Pnt ',[('Hrzn',P(0.)),('Vrtc',P(0.))]))]))],
 'two stops radial':[('GrFl',O('GrFl',on+[('Md  ',E('BlnM','Mltp')),('Opct',P(70.)),('Grad',G2),('Angl',A(90.)),('Type',E('GrdT','Rdl ')),('Rvrs',B(1)),('Dthr',B(0)),('Algn',B(1)),('Scl ',P(100.)),('Ofst',O('Pnt ',[('Hrzn',P(10.)),('Vrtc',P(-5.))]))]))],
 'outer glow':[('OrGl',O('OrGl',glow([])))],
 'inner glow':[('IrGl',O('IrGl',glow([('glwS',E('IGSr','SrcE'))])))],
 'stroke':[('FrFX',O('FrFX',on+[('Styl',E('FStl','OutF')),('PntT',E('FrFl','GrFl')),('Md  ',E('BlnM','Nrml')),('Opct',P(100.)),('Sz  ',X(6.)),('Grad',G),('Angl',A(0.)),('Type',E('GrdT','Lnr ')),('Rvrs',B(0)),('Scl ',P(100.)),('Algn',B(1)),('Ofst',O('Pnt ',[('Hrzn',P(0.)),('Vrtc',P(0.))])),('Dthr',B(0)),('Clr ',rgb(255,0,0))]))],
 'pattern':[('patternFill',O('patternFill',on+[('Md  ',E('BlnM','Nrml')),('Opct',P(75.)),('Ptrn',O('Ptrn',[('Nm  ',('TEXT','checks')),('Idnt',('TEXT','0a1b2c3d-0000-1111-2222-333344445555'))])),('Angl',A(0.)),('Scl ',P(150.)),('Algn',B(1)),('phase',O('Pnt ',[('Hrzn',('doub',3.)),('Vrtc',('doub',5.))]))]))],
 'blend if':None, 'plain':None}
def lfx(items): return u32(0)+u32(16)+desc('null',[('Scl ',P(100.)),('masterFXSwitch',B(1))]+items)
def block(k,d,pad=4): d+=b'\0'*(-len(d)%pad); return b'8BIM'+k+u32(len(d))+d
def layer(i,name,items,ranges=None):
    x=12+i; r=(8,x,H-8,x+60); w,h=r[3]-r[1],r[2]-r[0]
    col=(120+10*i,150,200-12*i)
    planes=[u16(0)+bytes([v])*(w*h) for v in (255,)+col]
    rec=b''.join(i32(v) for v in r)+u16(4)+b''.join(struct.pack('>h',c)+u32(len(p)) for c,p in zip((-1,0,1,2),planes))
    rec+=b'8BIMnorm'+bytes([255,0,0,0])
    rng=ranges or bytes([0,0,255,255])*2*5
    n=name.encode(); pas=bytes([len(n)])+n; pas+=b'\0'*(-len(pas)%4)
    extra=u32(0)+u32(len(rng))+rng+pas+block(b'luni',uni(name))+block(b'lyid',u32(i+2))
    if items: extra+=block(b'lfx2',lfx(items))
    return rec+u32(len(extra))+extra,b''.join(planes)
def patterns():
    n=8; ch=[]
    for c in range(3): ch.append(bytes((255 if ((x//4+y//4)%2) else (40,160,90)[c]) for y in range(n) for x in range(n)))
    rect=u32(0)+u32(0)+u32(n)+u32(n)
    arr=b''
    for c in range(26):
        if c<3: body=u32(8)+rect+u16(8)+b'\0'+ch[c]; arr+=u32(1)+u32(len(body))+body
        else: arr+=u32(0)
    vma=rect+u32(24)+arr
    ident=b'0a1b2c3d-0000-1111-2222-333344445555'
    pat=u32(1)+u32(3)+u16(n)+u16(n)+uni('checks')+bytes([len(ident)])+ident+u32(3)+u32(len(vma))+vma
    d=u32(len(pat))+pat; return d+b'\0'*(-len(d)%4)
L=[]
for i,(n,it) in enumerate(styles.items()):
    ranges=None
    if n=='blend if': ranges=bytes([40,80,200,230, 20,60,180,250])+bytes([0,0,255,255])*2+bytes([0,0,255,255])*2+bytes([10,30,255,255,0,0,255,255])+bytes([0,0,255,255])*2
    L.append(layer(i,n,it,ranges))
recs=struct.pack('>h',len(L))+b''.join(r for r,_ in L)+b''.join(p for _,p in L); recs+=b'\0'*(-len(recs)%4)
sect=u32(len(recs))+recs+u32(0)+block(b'Patt',patterns())
merged=u16(0)+b''.join(bytes([v])*(W*H) for v in(90,90,90))
open(sys.argv[1],'wb').write(b'8BPS'+u16(1)+bytes(6)+u16(3)+u32(H)+u32(W)+u16(8)+u16(3)+u32(0)+u32(0)+u32(len(sect))+sect+merged)
