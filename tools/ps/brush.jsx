function brush(work, s, property, asJSON, log, doc, psd, fill, close) {
    function setup(size, hardness, spacing, flow) {
        var desc=new ActionDescriptor(), ref=new ActionReference(), tip=new ActionDescriptor();
        ref.putEnumerated(s("brush"),s("ordinal"),s("targetEnum"));
        desc.putReference(s("null"),ref);
        tip.putUnitDouble(s("diameter"),s("pixelsUnit"),size);
        tip.putUnitDouble(s("roundness"),s("percentUnit"),100);
        tip.putUnitDouble(s("angle"),s("angleUnit"),0);
        tip.putUnitDouble(s("hardness"),s("percentUnit"),hardness);
        tip.putUnitDouble(s("spacing"),s("percentUnit"),spacing);
        desc.putObject(s("to"),s("computedBrush"),tip);
        executeAction(s("set"),desc,DialogModes.NO);
        desc=new ActionDescriptor(); ref=new ActionReference();
        ref.putClass(s("paintbrushTool"));
        desc.putReference(s("null"),ref);
        var options=new ActionDescriptor();
        options.putUnitDouble(s("opacity"),s("percentUnit"),100);
        options.putUnitDouble(s("flow"),s("percentUnit"),flow);
        options.putBoolean(s("useScatter"),false);
        options.putBoolean(s("useTipDynamics"),false);
        options.putBoolean(s("useTexture"),false);
        options.putBoolean(s("useColorDynamics"),false);
        options.putBoolean(s("usePaintDynamics"),false);
        options.putBoolean(s("useBrushPose"),false);
        options.putBoolean(s("smoothing"),false);
        options.putBoolean(s("wetEdges"),false);
        options.putBoolean(s("noise"),false);
        options.putBoolean(s("protectTexture"),false);
        options.putBoolean(s("repeat"),false);
        var secondary=new ActionDescriptor();
        secondary.putBoolean(s("useDualBrush"),false);
        options.putObject(s("dualBrush"),s("dualBrush"),secondary);
        options.putEnumerated(s("mode"),s("blendMode"),s("normal"));
        desc.putObject(s("to"),s("paintbrushTool"),options);
        executeAction(s("set"),desc,DialogModes.NO);
        var snapshot=property("currentToolOptions");
        var state=snapshot.getObjectValue(s("currentToolOptions"));
        for each(var key in ["useTipDynamics","useScatter","useTexture","useColorDynamics","usePaintDynamics",
                            "useBrushPose","noise","wetEdges","repeat","smoothing","protectTexture"]) {
            if (state.getBoolean(s(key))) throw Error("Unexpected brush option: "+key);
        }
        if (state.getObjectValue(s("dualBrush")).getBoolean(s("useDualBrush"))) throw Error("Dual brush");
        return asJSON(snapshot);
    }
    function stroke(d, start, stop, y) {
        var points=[];
        for (var i=0; i<2; i++) {
            var p=new PathPointInfo();
            p.kind=PointKind.CORNERPOINT;
            p.anchor=[i ? stop : start, y];
            p.leftDirection=p.rightDirection=p.anchor;
            points.push(p);
        }
        var sub=new SubPathInfo();
        sub.closed=false;
        sub.operation=ShapeOperation.SHAPEADD;
        sub.entireSubPath=points;
        var path=d.pathItems.add("stroke",[sub]);
        path.strokePath(ToolType.BRUSH,false);
        path.remove();
    }
    var oldTool=app.currentTool, color=app.foregroundColor, out=[];
    app.currentTool="paintbrushTool";
    var previous=property("currentToolOptions").getObjectValue(s("currentToolOptions"));
    var black=new SolidColor();
    black.rgb.hexValue="000000";
    app.foregroundColor=black;
    function sample(depth, size, hardness, line) {
        var tag=(line ? "line" : "dot")+"-"+depth+"-"+size+"-"+hardness;
        var radius=size+32, x=radius+0.5, length=line ? size*4 : 0.5;
        var d=doc(2*radius+1+(line ? length : 0),2*radius+1,depth,false);
        try {
            var state=setup(size,hardness,line ? 25 : 400,line ? 10 : 100);
            stroke(d,x,x+length,x);
            psd(d,tag,false);
            out.push(tag+"\t"+state);
        } finally {close(d);}
    }
    try {
        for each(var depth in [8,16])
            for each(var size in [100,500])
                for each(var hardness in [0,25,50,75,100])
                    for each(var line in [false,true])
                        sample(depth,size,hardness,line);
        for each(var extra in [10,20,30,40,60,70,80,90]) sample(16,500,extra,false);
    } finally {
        log("brush-states.txt",out);
        var desc=new ActionDescriptor(), ref=new ActionReference();
        ref.putClass(s("paintbrushTool"));
        desc.putReference(s("null"),ref);
        desc.putObject(s("to"),s("paintbrushTool"),previous);
        executeAction(s("set"),desc,DialogModes.NO);
        app.foregroundColor=color;
        app.currentTool=oldTool;
    }
    return out.length;
}
