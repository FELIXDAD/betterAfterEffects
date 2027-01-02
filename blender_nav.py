import bpy,json,math,sys,traceback
from mathutils import Matrix,Vector,Quaternion
from pathlib import Path
from bpy_extras.view3d_utils import location_3d_to_region_2d
out=Path(sys.argv[-1])
log={}
def mat(m): return [round(x,7) for row in m for x in row]
def main():
    w=bpy.context.window_manager.windows[0]
    a=next(a for a in w.screen.areas if a.type=='VIEW_3D')
    s=a.spaces.active
    r=next(r for r in a.regions if r.type=='WINDOW')
    v=s.region_3d
    cube=bpy.data.objects['Cube']
    cam=bpy.data.objects['Camera']
    p=bpy.context.preferences
    p.view.smooth_view=0
    f=p.system.ui_scale
    x=r.x+r.width//2
    y=r.y+r.height//2
    d=int(100*f)
    q=v.view_rotation.copy()
    dist=v.view_distance
    loc=v.view_location.copy()
    def event(key,value='PRESS',X=x,Y=y,**mods):
        try:w.event_simulate(type=key,value=value,x=X,y=Y,**mods)
        except Exception as e:log.setdefault("errors",[]).append(str(e)[:175])
        return .075
    def state():
        with bpy.context.temp_override(window=w,area=a,region=r): v.update()
        def screen(point):
            uv=location_3d_to_region_2d(r,v,point)
            return [round((uv.x-r.width*.5)/f,5),round((r.height*.5-uv.y)/f,5)] if uv else None
        return dict(view=mat(v.view_matrix),inv=mat(v.view_matrix.inverted()),pivot=list(v.view_location),dist=v.view_distance,proj=v.view_perspective,screen=screen(cube.location),cube=mat(cube.matrix_world),cam=mat(cam.matrix_world),scale=v.window_matrix[0][0]*r.width*.5/f,rotation=list(v.view_rotation))
    def reset():
        v.view_perspective='PERSP'
        v.view_rotation=q
        v.view_distance=dist
        v.view_location=loc
        cube.location=(0,0,0)
        cube.rotation_euler=(0,0,0)
        cube.scale=(1,1,1)
        p.inputs.use_rotate_around_active=False
        cube.select_set(True)
        a.tag_redraw()
    log['meta']=[bpy.app.version_string,r.width,r.height,f,x,y,s.lens,p.inputs.view_rotate_method,p.inputs.view_zoom_method,p.inputs.use_rotate_around_active]
    yield event("MOUSEMOVE","NOTHING")
    log['base']=state()
    for name,dx,dy,mods in [('right',d,0,{}),('left',-d,0,{}),('up',0,d,{}),('down',0,-d,{}),('pan',d,d,{'shift':True}),('near',d,d,{'shift':True}),('ctrlup',0,d,{'ctrl':True}),('ctrldown',0,-d,{'ctrl':True}),('unselected',d,0,{}),('selected',d,0,{}),('around',d,0,{}),('camera',d,0,{}),('top',d,0,{}),('bottomUp',0,d,{}),('ball',d,0,{}),('ballup',0,d,{})]:
        reset()
        if name=='near': v.view_distance=dist/2
        if name in ('unselected','selected','around'):
            cube.location=(2.,1.,0.)
            cube.select_set(name!='unselected')
            p.inputs.use_rotate_around_active=name=='around'
        bx,by=x,y
        btn='MIDDLEMOUSE'
        if name.startswith('ball'):
            bx,by=r.x+r.width-int(55*f),r.y+r.height-int(74*f)
            btn='LEFTMOUSE'
        yield event('MOUSEMOVE','NOTHING',bx,by)
        if name=='camera': yield event('NUMPAD_0')
        if name=='top': yield event('NUMPAD_7')
        if name=='bottomUp':yield event('NUMPAD_7',ctrl=True)
        log[name+'_start']=state()
        yield event(btn,'PRESS',bx,by,**mods)
        yield event('MOUSEMOVE','NOTHING',bx+dx,by+dy,**mods)
        yield event(btn,'RELEASE',bx+dx,by+dy,**mods)
        log[name]=state()
        if name.startswith("ball"):yield event("ESC")
    for key in ['WHEELUPMOUSE','WHEELDOWNMOUSE','NUMPAD_2','NUMPAD_4','NUMPAD_6','NUMPAD_8','NUMPAD_1','NUMPAD_3','NUMPAD_7','NUMPAD_9','NUMPAD_5','NUMPAD_0','NUMPAD_PLUS','NUMPAD_MINUS','NUMPAD_PERIOD','ctrl-NUMPAD_4','ctrl-NUMPAD_6','ctrl-NUMPAD_2','ctrl-NUMPAD_8','ctrl-NUMPAD_7']:
        reset()
        yield event('MOUSEMOVE','NOTHING')
        yield event(key.split('-')[-1],ctrl=key.startswith('ctrl-'))
        log[key]=state()
        if key in ['NUMPAD_1','NUMPAD_3','NUMPAD_7']:
            yield event('NUMPAD_9')
            log[key+'-9']=state()
    for name,key,mods in [('panpad','TRACKPADPAN',{}),('shiftpad','TRACKPADPAN',{'shift':True}),('pinch','TRACKPADZOOM',{})]:
        reset()
        yield event('MOUSEMOVE','NOTHING')
        yield event(key,'NOTHING',x+20,y+20,**mods)
        log[name]=state()
    for axis,view,ctrl in [('front','NUMPAD_1',False),('side','NUMPAD_3',False),('back','NUMPAD_1',True),('bottom','NUMPAD_7',True)]:
        reset()
        yield event('MOUSEMOVE','NOTHING')
        yield event(view,ctrl=ctrl)
        log[axis]=state()
        out.write_text(json.dumps(log))
        for mode in ('G','GX','GY','GZ','R','S'):
            for direct,dx,dy in [('right',d,0),('up',0,d)]:
                bx,by=x+int(70*f),y+int(40*f)
                yield event('MOUSEMOVE','NOTHING',bx,by)
                for k in mode:
                    yield event(k,'PRESS',bx,by)
                    yield event(k,'RELEASE',bx,by)
                yield event('MOUSEMOVE','NOTHING',bx+dx,by+dy)
                log[axis+mode+direct]=state()
                yield event('ESC','PRESS',bx+dx,by+dy)
    out.write_text(json.dumps(log))
g=main()
def tick():
    try:return next(g)
    except StopIteration:pass
    except Exception:log['error']=traceback.format_exc()
    out.write_text(json.dumps(log))
    bpy.ops.wm.quit_blender()
bpy.app.timers.register(tick,first_interval=2.)
