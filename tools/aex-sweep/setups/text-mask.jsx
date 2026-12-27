// Text and masks to shine, stroke or emit from: a curved mask on the layer, a text layer below the effect.
function setup(comp, layer, effect) {
    outline(layer, W / 2, H / 2, H / 3);
    words(comp, "Glow 3", 110).moveAfter(layer);
}
