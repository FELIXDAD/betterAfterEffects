// Lights that emit or shade: one of each kind, the first with the name Trapcode looks for.
function setup(comp, layer, effect) {
    camera(comp);
    var e = light(comp, "Emitter", LightType.POINT, 100, 90, -40), p = e.property("ADBE Transform Group").property("ADBE Position");
    p.setValueAtTime(0, [60, 60, 0]); p.setValueAtTime(3, [420, 200, -120]);
    light(comp, "Spot", LightType.SPOT, 380, 40, -200);
    light(comp, "Shadow", LightType.POINT, 240, 20, -100);
    light(comp, "Ambient", LightType.AMBIENT, 0, 0, 0);
}
