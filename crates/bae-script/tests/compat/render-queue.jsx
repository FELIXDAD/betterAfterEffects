var comp = app.project.items.addComp("Queued title", 256, 128, 1, 3, 24);
var q = app.project.renderQueue;
var job = q.items.add(comp);
// A movie's file has the movie's extension and no frame numbers (AE 26.2.1).
job.outputModule(1).file = new File(Folder.current + "/titles_[####].png");
if (job.outputModule(1).file.name !== "titles.mp4") throw Error("movie file " + job.outputModule(1).file.name);
job.outputModule(1).applyTemplate("_HIDDEN X-Factor 8 Premul");
job.outputModule(1).file = new File(Folder.current + "/titles_[####].png");
job.render = false;
if (q.numItems !== 1 || q.item(1).comp.id !== comp.id || q.items[1].render ||
    q.item(1).outputModule(1).file.name !== "titles_[####].png") throw Error("render queue");
