// psd_styles.aep: a Photoshop file with a layer for each layer style AE's scripts cannot set (gradients in Gradient
// Overlay and the glows, a gradient Stroke, Pattern Overlay, Blend If; build_psd_styles.py makes it), imported as a
// composition. AE keeps the gradients in the project; the pattern, the stroke's gradient and Blend If it takes from the
// Photoshop file when it draws.
var options = new ImportOptions(new File("/tmp/bae-psd-styles/styles.psd"));
options.importAs = ImportAsType.COMP;
var comp = app.project.importFile(options);
app.project.save(new File(Folder.temp.fsName + "/psd_styles.aep"));
