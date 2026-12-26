function styles(work, s, property, asJSON, log, doc, psd, fill, close) {
    var rows=[], alpha, bands;
    function effect(type, rgb, i) {
        var fx=new ActionDescriptor(), color=new ActionDescriptor();
        fx.putBoolean(s("enabled"),true);
        fx.putBoolean(s("present"),true);
        fx.putBoolean(s("showInDialog"),true);
        fx.putEnumerated(s("mode"),s("blendMode"),s("normal"));
        color.putDouble(s("red"),rgb[0]);
        color.putDouble(s("grain"),rgb[1]);
        color.putDouble(s("blue"),rgb[2]);
        fx.putObject(s("color"),s("RGBColor"),color);
        fx.putUnitDouble(s("opacity"),s("percentUnit"),alpha);
        if (type==="frameFX") {
            fx.putEnumerated(s("style"),s("frameStyle"),s("outsetFrame"));
            fx.putEnumerated(s("paintType"),s("frameFill"),s("solidColor"));
            fx.putUnitDouble(s("size"),s("pixelsUnit"),bands?5*(i+1):8);
        }
        if (type==="dropShadow") {
            fx.putBoolean(s("useGlobalAngle"),false);
            fx.putUnitDouble(s("localLightingAngle"),s("angleUnit"),180);
            fx.putUnitDouble(s("distance"),s("pixelsUnit"),24);
            fx.putUnitDouble(s("chokeMatte"),s("pixelsUnit"),0);
            fx.putUnitDouble(s("blur"),s("pixelsUnit"),0);
            fx.putUnitDouble(s("noise"),s("percentUnit"),0);
        }
        return fx;
    }
    function apply(type,colors) {
        var ref=new ActionReference(), cmd=new ActionDescriptor(), effects=new ActionDescriptor();
        ref.putProperty(s("property"),s("layerEffects"));
        ref.putEnumerated(s("layer"),s("ordinal"),s("targetEnum"));
        cmd.putReference(s("null"),ref);
        effects.putUnitDouble(s("scale"),s("percentUnit"),100);
        var list=new ActionList();
        for (var i=0;i<colors.length;i++) list.putObject(s(type),effect(type,colors[i],i));
        effects.putList(s(type+"Multi"),list);
        cmd.putObject(s("to"),s("layerEffects"),effects);
        executeAction(s("set"),cmd,DialogModes.NO);
    }
    var d=doc(128,96,8,false);
    try {
        var l=d.artLayers.add();
        l.name="Square";
        fill(d,[32,20,80,76],"808080");
        for each (var type in ["dropShadow","frameFX","solidFill"]) {
            var colors=[[255,0,0],[0,255,0],[0,0,255]];
            var tests=["01","012","210","012-half"];
            if (type==="frameFX") tests.push("012-bands");
            for each (var test in tests) {
                var order=test.split("-")[0].split("");
                bands=test==="012-bands";
                alpha=test==="012-half" || bands ? 50 : 100;
                var sequence=[];
                for (var j=0;j<order.length;j++) sequence.push(colors[order[j]]);
                var tag="style-"+type+"-"+test;
                apply(type,sequence);
                rows.push(tag+"\t"+asJSON(property("layerEffects","layer")));
                psd(d,tag,true);
                psd(d,tag+"-flat",false);
            }
        }
    } finally {log("style-states.txt",rows);close(d);}
    return rows.length;
}
