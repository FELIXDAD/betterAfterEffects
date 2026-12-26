function clipping(work, s, property, asJSON, log, doc, psd, fill, close) {
    var rows=[], d, base, floor, a, b;
    function layer(name, rect, color) {
        var item=d.artLayers.add();
        item.name=name;
        fill(d,rect,color);
        return item;
    }
    function capture(tag) {
        var description=[];
        for (var i=0;i<d.layers.length;i++) {
            var l=d.layers[i];
            description.push([l.name,l.grouped,l.visible,l.id].join(","));
        }
        rows.push([tag,d.activeLayer.name,d.historyStates.length,d.activeHistoryState.name,
                  description.join("|")].join("\t"));
        psd(d,"clip-"+tag,true);
    }
    for each (var op in ["hide","delete","move","insert","gap","moveUp","betweenA","betweenB"]) {
        d=doc(96,64,8,true);
        try {
            floor=d.activeLayer; floor.name="Floor";
            fill(d,[0,0,96,64],"FFFFFF");
            base=layer("Base",[24,0,72,64],"404040");
            a=layer("A",[0,8,96,24],"FF0000");
            a.grouped=true;
            b=layer("B",[0,40,96,56],"0000FF");
            b.grouped=true;
            if (op==="hide") capture("before");
            if (op==="gap") d.activeLayer=a;
            else d.activeLayer=base;
            if (op==="hide") base.visible=false;
            if (op==="delete") base.remove();
            if (op==="move") base.move(floor,ElementPlacement.PLACEAFTER);
            if (op==="moveUp") base.move(b,ElementPlacement.PLACEBEFORE);
            if (op==="insert" || op==="gap") layer("New",[8,26,88,38],"00FF00");
            if (op==="betweenA" || op==="betweenB") {
                d.activeLayer=b;
                var middle=layer("New",[8,26,88,38],"00FF00");
                if (middle.grouped) middle.grouped=false;
                middle.move(op==="betweenA"?a:b,ElementPlacement.PLACEAFTER);
            }
            capture(op);
        } finally {close(d);}
    }
    log("clip-states.txt",rows);
    return rows.length;
}
