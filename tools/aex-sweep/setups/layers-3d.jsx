// Layers in space that an effect copies or lights: two solids and a text, 3D, and a camera.
function setup(comp, layer, effect) {
    var t = words(comp, "Deep", 90), n = [comp.layer("disc"), t];
    for (var i = 0; i < n.length; i++) n[i].threeDLayer = true;
    put(t, "Position", [W * 0.4, H * 0.5, 120]);
    camera(comp);
}
