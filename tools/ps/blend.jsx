function blends(work, s, property, asJSON, log, doc, psd, fill, close) {
    var modes="NORMAL DISSOLVE DARKEN MULTIPLY COLORBURN LINEARBURN DARKERCOLOR LIGHTEN SCREEN COLORDODGE LINEARDODGE LIGHTERCOLOR OVERLAY SOFTLIGHT HARDLIGHT VIVIDLIGHT LINEARLIGHT PINLIGHT HARDMIX DIFFERENCE EXCLUSION SUBTRACT DIVIDE HUE SATURATION COLORBLEND LUMINOSITY".split(" ");
    var rows=[];
    function input(format, name) {
        var f=new File(work+"/blend/"+format+"-"+name+(format==="rgb32"?".tif":".psd"));
        if (!f.exists) throw Error("Generate the inputs first");
        return app.open(f);
    }
    function group(format) {
        var d=input(format,"base"), top;
        try {
            var src=input(format,"top");
            try {
                top=src.activeLayer.duplicate(d,ElementPlacement.PLACEATBEGINNING);
            } finally {close(src);}
            app.activeDocument=d;
            top=d.layers[0];
            d.activeLayer=top;
            if (d.layers.length!==2 || top.isBackgroundLayer) throw Error("Layer copy failed");
            psd(d,"blend/"+format+"-layers",true);
            for (var i=0;i<modes.length;i++) {
                var key=modes[i];
                top.blendMode=BlendMode.NORMAL;
                try {
                    top.blendMode=BlendMode[key];
                } catch(e) {
                    rows.push([format,key,"set-error",e.number].join("\t"));
                    continue;
                }
                var result=String(top.blendMode).split(".").pop();
                if (result!==key) {
                    rows.push([format,key,"readback",result].join("\t"));
                    continue;
                }
                for each (var test in ["full","fill","opacity"]) {
                    top.opacity=test==="opacity" ? 50 : 100;
                    top.fillOpacity=test==="fill" ? 50 : 100;
                    var tag=format+"-"+key+"-"+test;
                    var opacity=top.opacity, fillOpacity=top.fillOpacity;
                    if (Math.abs(opacity-(test==="opacity"?50:100))>0.5 ||
                        Math.abs(fillOpacity-(test==="fill"?50:100))>0.5) {
                        rows.push([format,key,test,"unavailable",opacity,fillOpacity].join("\t"));
                        continue;
                    }
                    psd(d,"blend/"+tag,false);
                    rows.push([format,key,test,"ok",opacity,fillOpacity].join("\t"));
                }
            }
        } finally {
            close(d);
            log("blend/"+format+".txt",rows);
            rows=[];
        }
    }
    var dialogs=app.displayDialogs;
    try {
        app.displayDialogs=DialogModes.NO;
        for each (var format in ["rgb8","rgb16","rgb32","cmyk8","lab8"]) group(format);
    } finally {app.displayDialogs=dialogs;}
    return "done";
}
