// Where After Effects draws a character that a text animator moves while the shutter is open
// (AE-ANI-104): tools/ae/ae_script moving_characters.jsx. A dash one pixel high goes straight
// down; each line has the pixels below each other, from which the places can be read.
app.project.bitsPerChannel=32; app.project.linearizeWorkingSpace=false;
var W=40, H=1000, out=app.project.items.addComp("out",W,H,1,1,25), n=0;
function P(o,m){return o.property("ADBE Transform Group").property(m);}
// A comp in which a dash moves d px down while the shutter is open: spf samples, limit lim.
function dash(d,spf,lim,text,setup){ n++; var c=app.project.items.addComp("t"+n,W,H,1,1,25); c.motionBlur=true; c.shutterAngle=180; c.shutterPhase=-90; c.motionBlurSamplesPerFrame=spf; c.motionBlurAdaptiveSampleLimit=lim; var V=d*50, l;
 if(text){ l=c.layers.addText(text); var s=l.property("Source Text").value; s.resetCharStyle(); s.font="Helvetica-Bold"; s.fontSize=100; s.applyFill=true; s.fillColor=[1,1,1]; s.applyStroke=false; l.property("Source Text").setValue(s); P(l,"ADBE Position").setValue([-20,H/2-V/2]);
  var a=l.property("ADBE Text Properties").property("ADBE Text Animators").addProperty("ADBE Text Animator"); a.property("ADBE Text Animator Properties").addProperty("ADBE Text Position 3D").setValuesAtTimes([0,1],[[0,0,0],[0,V,0]]); if(setup) setup(c,l,a,V); }
 else { l=c.layers.addSolid([1,1,1],"s",200,10,1); P(l,"ADBE Position").setValuesAtTimes([0,1],[[20,H/2-V/2],[20,H/2+V/2]]); }
 l.motionBlur=true; return c; }
function col(c,x,y0,y1){ var l=out.layers.add(c), t; l.name="L"+n; P(l,"ADBE Anchor Point").setValue([0,0]); P(l,"ADBE Position").setValue([0,0]); t=out.layers.addText("x");
 t.property("ADBE Text Properties").property("ADBE Text Document").expression="var l=thisComp.layer('L"+n+"'),r=[];for(var y="+y0+";y<"+y1+";y++)r.push(l.sampleImage(["+x+",y],[0.5,0.5],true,0.52)[3].toPrecision(7));r.join(' ')";
 var v=String(t.property("ADBE Text Properties").property("ADBE Text Document").valueAtTime(0.52,false).text); t.remove(); l.remove(); return v; }
function go(d,spf,lim,sz){ var c=dash(d,spf,lim,"\u2014",function(c,l){ var s=l.property("Source Text").value; s.fontSize=sz; l.property("Source Text").setValue(s); P(l,"ADBE Position").setValue([15,P(l,"ADBE Position").value[1]]); }); var y0=Math.floor(485+d/2), y1=Math.ceil(503+d*1.5); say("G "+d+" "+spf+" "+lim+" "+sz+" "+y0+" "+col(c,20,y0,y1)); }
var D=[0,6,10,12,14,18,20,22,24,26,28,30,36,44,50,64,90,130,200]; for(var i=0;i<D.length;i++) go(D[i],16,128,10);
var E=[22,44,90,200]; for(i=0;i<E.length;i++) go(E[i],16,16,10); for(i=0;i<E.length;i++) go(E[i],16,256,10);
function thin(c,l,x){ var s=l.property("Source Text").value; s.fontSize=10; l.property("Source Text").setValue(s); P(l,"ADBE Position").setValue([15,480]); }
// one dash, keys (time in shutters from its opening, px)
function keyed(tag,K){ var c=dash(0,16,128,"\u2014",function(c,l,a){ thin(c,l); var p=a.property("ADBE Text Animator Properties").property("ADBE Text Position 3D"); while(p.numKeys) p.removeKey(1); for(var i=0;i<K.length;i++) p.setValueAtTime(0.51+K[i][0]*0.02,[0,K[i][1],0]); }); say("K "+tag+" "+col(c,20,470,700)); }
keyed("still_then_40",[[-5,0],[.5,0],[5.5,200]]);          // 20 px in the second half
keyed("40_then_still",[[-4.5,-200],[.5,0],[5,0]]);          // 20 px in the first half
keyed("still_then_90",[[-5,0],[.5,0],[5.5,450]]);
keyed("90_then_still",[[-4.5,-450],[.5,0],[5,0]]);
keyed("last_quarter_160",[[-5,0],[.75,0],[5.75,800]]);      // 40 px in the last quarter
keyed("slow_then_fast",[[-4.5,-50],[.5,0],[5.5,300]]);      // 10 a shutter, then 60
keyed("fast_then_slow",[[-4.5,-300],[.5,0],[5.5,50]]);
keyed("there_and_back",[[-.5,-40],[.5,0],[1.5,-40]]);       // 20 px down, 20 up
// two dashes: the first d1, the second d2 px in the shutter
function two(d1,d2){ n++; var c=app.project.items.addComp("w"+n,W,H,1,1,25),l=c.layers.addText("\u2014\u2014"),s=l.property("Source Text").value; c.motionBlur=true;c.shutterAngle=180;c.shutterPhase=-90;c.motionBlurSamplesPerFrame=16;c.motionBlurAdaptiveSampleLimit=128;
 s.resetCharStyle(); s.font="Helvetica-Bold"; s.fontSize=10; s.applyFill=true; s.fillColor=[1,1,1]; s.applyStroke=false; l.property("Source Text").setValue(s); P(l,"ADBE Position").setValue([5,480]); l.motionBlur=true; var A=l.property("ADBE Text Properties").property("ADBE Text Animators"),D=[d1,d2];
 for(var i=0;i<2;i++){ var a=A.addProperty("ADBE Text Animator"); a.property("ADBE Text Animator Properties").addProperty("ADBE Text Position 3D").setValuesAtTimes([0.51,1.01],[[0,0,0],[0,D[i]*25,0]]); a=l.property("ADBE Text Properties").property("ADBE Text Animators").property(i+1); var r=a.property("ADBE Text Selectors").addProperty("ADBE Text Selector"); r.property("ADBE Text Range Advanced").property("ADBE Text Range Units").setValue(2); r.property("ADBE Text Index Start").setValue(i); r.property("ADBE Text Index End").setValue(i+1); }
 say("W "+d1+","+d2+" first "+col(c,9,470,700)); say("W "+d1+","+d2+" second "+col(c,19,470,700)); }
two(10,90); two(90,10); two(10,10); two(20,36);
