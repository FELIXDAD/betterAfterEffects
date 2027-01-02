import struct,sys
from pathlib import Path
w,h=map(int,sys.argv[2:4])
def pack(fmt,*v): return struct.pack('>'+fmt,*v)
def blob(b): return pack('I',len(b))+b
def word(t):
 u=(t+'\0').encode('utf-16be')
 return pack('I',len(u)//2)+u
def tag(k,b):
 return b'8BIM'+k+blob(b)+b'\0'*(len(b)%2)
def name(k): return pack('I',0 if len(k)==4 else len(k))+k
def desc(k,rows):
 return word('')+name(k)+pack('I',len(rows))+b''.join(name(a)+b+c for a,b,c in rows)
def stop(v):
 rgb=desc(b'RGBC',[(c,b'doub',pack('d',255.*v)) for c in (b'Rd  ',b'Grn ',b'Bl  ')])
 return b'Objc'+desc(b'Clrt',[(b'Clr ',b'Objc',rgb),(b'Type',b'enum',name(b'Clry')+name(b'UsrS')),(b'Lctn',b'long',pack('I',4096*v)),(b'Mdpn',b'long',pack('I',50))])
def opacity(v):
 return b'Objc'+desc(b'TrnS',[(b'Opct',b'UntF',b'#Prc'+pack('d',100.)),(b'Lctn',b'long',pack('I',4096*v)),(b'Mdpn',b'long',pack('I',50))])
grad=desc(b'Grdn',[(b'Nm  ',b'TEXT',word('BW')),(b'GrdF',b'enum',name(b'GrdF')+name(b'CstS')),(b'Intr',b'doub',pack('d',4096.)),(b'Clrs',b'VlLs',pack('I',2)+stop(0)+stop(1)),(b'Trns',b'VlLs',pack('I',2)+opacity(0)+opacity(1))])
fill=pack('I',16)+desc(b'null',[(b'Angl',b'UntF',b'#Ang'+pack('d',0.)),(b'Type',b'enum',name(b'GrdT')+name(b'Lnr ')),(b'Scl ',b'UntF',b'#Prc'+pack('d',100.)),(b'Grad',b'Objc',grad)])
rect=pack('4i',0,0,h,w)
white=b'\xff'*(w*h)
ramp=bytes(round(255*x/(w-1)) for x in range(w))*h
def row(title,top):
 channels=[0,1,2]+([-1,-2] if top else [])
 mask=rect+b'\xff\0\0\0' if top else b''
 extra=blob(mask)+blob(b'')+bytes([len(title)])+title+b'\0'*((-len(title)-1)%4)
 if top:extra+=tag(b'GdFl',fill)
 header=rect+pack('H',len(channels))+b''.join(pack('hI',i,w*h+2) for i in channels)
 header+=b'8BIMnorm'+bytes([255,0,0 if top else 1,0])+blob(extra)
 data=b''.join(b'\0\0'+(ramp if top and i>=0 else white) for i in channels)
 return header,data
lo=row(b'Background',False);hi=row(b'Gradient Fill 1',True)
layers=pack('h',2)+lo[0]+hi[0]+lo[1]+hi[1]
res=b'8BIM'+pack('H',1005)+b'\0\0'+blob(pack('IHHIHH',72<<16,1,1,72<<16,1,1))
psd=b'8BPS'+pack('H',1)+bytes(6)+pack('HIIHH',3,h,w,8,3)+blob(b'')+blob(res)+blob(blob(layers)+blob(b''))+b'\0\0'+ramp*3
Path(sys.argv[1]).write_bytes(psd)
