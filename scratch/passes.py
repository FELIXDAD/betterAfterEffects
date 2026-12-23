# passes.py <log>: GPU time per pass label over the steady part, overlapping passes sharing the time.
import sys,re,collections
ps=[]
for l in open(sys.argv[1]):
    if l.startswith('CB '): continue
    p=l.rstrip('\n').split(' ',6)
    k=p[0]; s0,e0,s1,e1=map(int,p[1:5]); label=p[6]
    BAD=2**64-1
    parts=[(s0,e0)] if k=='C' else [(s0,e0),(s1,e1)]
    parts=[(a,b) for a,b in parts if a not in(0,BAD) and b not in(0,BAD) and b>a]
    m=re.match(r'(.*) (\d+)x(\d+)$',label)
    if m: name=m[1]; area=int(m[2])*int(m[3])
    else:
        name=label; w,h=map(int,p[5].split('x')); area=w*h
        if k=='R': name+=' full' if area>8e6 else ' part'
    ps.append((k+' '+name,area,parts))
allp=sorted((a,b,i) for i,(n,ar,pp) in enumerate(ps) for a,b in pp)
t0,t1=allp[0][0],max(b for a,b,_ in allp)
F=[float(x) for x in sys.argv[2:4]] or [.5,.95]
lo=t0+(t1-t0)*F[0]; hi=t0+(t1-t0)*F[1]
ev=[]
for a,b,i in allp:
    a=max(a,lo);b=min(b,hi)
    if b>a: ev+= [(a,1,i),(b,-1,i)]
ev.sort()
act=collections.Counter(); share=collections.Counter(); last=lo; idle=0
for t,d,i in ev:
    if t>last:
        if act:
            q=(t-last)/len(act)
            for j in act: share[j]+=q
        else: idle+=t-last
        last=t
    if d>0: act[i]+=1
    else:
        act[i]-=1
        if act[i]<=0: del act[i]
idle+=hi-last
tot=collections.Counter();n=collections.Counter();px=collections.Counter()
for i,t in share.items():
    k,ar,_=ps[i]; tot[k]+=t; n[k]+=1; px[k]+=ar
span=hi-lo
nf=next((n[k] for k in n if 'bae-render.output' in k),1)
print(f"window {span/1e6:.0f} ms, ~{nf} frames, idle {idle/span*100:.0f}%, per frame {span/1e6/nf:.1f} ms")
for k,t in tot.most_common(20):
    print(f"{t/1e6/nf:7.2f} ms/frame  {n[k]/nf:6.1f} x {t/n[k]/1e3:8.1f} us  {px[k]/n[k]/1e6:6.2f} MP  {k}")
