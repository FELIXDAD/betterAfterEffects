//! The expression language menu (the ▸ button of an expression row): AE's groups
//! in AE's order, the items inserted as written. AE shows this menu in English in
//! every language.

pub(crate) mod assist;
mod field;
mod typing;
pub(crate) use field::height as field_height;

use egui::Ui;

use crate::common;

/// Both expression editors lose focus on Escape. Completion consumes its
/// own Escape first. A cancelled draft must never enter project history.
pub(crate) fn finish_edit(
    ui: &Ui,
    cx: &mut bae_ui::PanelContext<'_>,
    path: &bae_model::PrimPath,
    attr: &str,
    expr: &bae_model::Expression,
    draft: String,
) {
    let session = common::session(cx.resources);
    if draft != expr.source && !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        let group = session.lock().expression_group(path, attr);
        cx.invoke_with(
            "attr.set_expression",
            serde_json::json!({"path": path, "attr": attr, "source": draft, "enabled": expr.enabled,
                "undo_group": group}),
        );
    }
    session.lock().expression_written();
}

/// The evaluated property's diagnostic, or a syntax error in its uncommitted draft.
pub(crate) fn inline_error(
    ui: &egui::Ui,
    resources: &bae_app::Resources,
    path: &bae_model::PrimPath,
    attr: &str,
    source: &str,
    stored: &str,
) -> Option<String> {
    if !crate::prefs::current(resources).bool("scripting_expressions.expr_inline_errors") {
        return None;
    }
    if source != stored {
        let id = egui::Id::new(("expression-draft-diagnostic", path, attr));
        return ui.data_mut(|d| {
            let previous = d.get_temp_mut_or_default::<(String, Option<String>)>(id);
            if previous.0 != source {
                source.clone_into(&mut previous.0);
                previous.1 = bae_anim::expression_syntax_error(source);
            }
            previous.1.clone()
        });
    }
    resources
        .get::<crate::SharedSession>()?
        .lock()
        .expr_errors
        .iter()
        .find(|e| e.prim == *path && e.attr == attr)
        .map(|e| crate::viewer::errors::message(&e.message))
}

/// One row of the editor, with the complete diagnostic available on hover.
pub(crate) fn error_line(ui: &mut egui::Ui, area: egui::Rect, message: &str) {
    let text = egui::RichText::new(message.lines().next().unwrap_or(message))
        .color(crate::viewer::errors::YELLOW);
    ui.put(area, egui::Label::new(text).truncate())
        .on_hover_text(message);
}

enum Group {
    Items(&'static [&'static str]),
    Sub(&'static [(&'static str, &'static [&'static str])]),
}

const MENU: &[(&str, Group)] = &[
    (
        "Global",
        Group::Items(&[
            "comp(name)",
            "footage(name)",
            "thisComp",
            "thisLayer",
            "thisProperty",
            "time",
            "colorDepth",
            "posterizeTime(updatesPerSecond)",
            "timeToFrames(t = time + thisComp.displayStartTime, fps = 1.0 / thisComp.frameDuration, isDuration = false)",
            "framesToTime(frames, fps = 1.0 / thisComp.frameDuration)",
            "timeToTimecode(t = time + thisComp.displayStartTime, timecodeBase = 30, isDuration = false)",
            "timeToNTSCTimecode(t = time + thisComp.displayStartTime, ntscDropFrame = false, isDuration = false)",
            "timeToFeetAndFrames(t = time + thisComp.displayStartTime, fps = 1.0 / thisComp.frameDuration, framesPerFoot = 16, isDuration = false)",
            "timeToCurrentFormat(t = time + thisComp.displayStartTime, fps = 1.0 / thisComp.frameDuration, isDuration = false)",
        ]),
    ),
    (
        "Vector Math",
        Group::Items(&[
            "add(vec1, vec2)",
            "sub(vec1, vec2)",
            "mul(vec, amount)",
            "div(vec, amount)",
            "clamp(value, limit1, limit2)",
            "dot(vec1, vec2)",
            "cross(vec1, vec2)",
            "normalize(vec)",
            "length(vec)",
            "length(point1, point2)",
            "lookAt(fromPoint, atPoint)",
        ]),
    ),
    (
        "Random Numbers",
        Group::Items(&[
            "seedRandom(offset, timeless = false)",
            "random()",
            "random(maxValOrArray)",
            "random(minValOrArray, maxValOrArray)",
            "gaussRandom()",
            "gaussRandom(maxValOrArray)",
            "gaussRandom(minValOrArray, maxValOrArray)",
            "noise(valOrArray)",
        ]),
    ),
    (
        "Interpolation",
        Group::Items(&[
            "linear(t, tMin, tMax, value1, value2)",
            "linear(t, value1, value2)",
            "ease(t, value1, value2)",
            "ease(t, tMin, tMax, value1, value2)",
            "easeIn(t, value1, value2)",
            "easeIn(t, tMin, tMax, value1, value2)",
            "easeOut(t, value1, value2)",
            "easeOut(t, tMin, tMax, value1, value2)",
        ]),
    ),
    (
        "Color Conversion",
        Group::Items(&[
            "rgbToHsl(rgbaArray)",
            "hslToRgb(hslaArray)",
            "hexToRgb(hexString)",
        ]),
    ),
    (
        "Other Math",
        Group::Items(&["degreesToRadians(degrees)", "radiansToDegrees(radians)"]),
    ),
    (
        "JavaScript Math",
        Group::Items(&[
            "Math.cos(value)",
            "Math.acos(value)",
            "Math.tan(value)",
            "Math.atan(value)",
            "Math.atan2(y, x)",
            "Math.sin(value)",
            "Math.sqrt(value)",
            "Math.exp(value)",
            "Math.pow(value, exponent)",
            "Math.log(value)",
            "Math.abs(value)",
            "Math.round(value)",
            "Math.ceil(value)",
            "Math.floor(value)",
            "Math.min(value1, value2)",
            "Math.max(value1, value2)",
            "Math.PI",
            "Math.E",
            "Math.LOG2E",
            "Math.LOG10E",
            "Math.LN2",
            "Math.LN10",
            "Math.SQRT2",
            "Math.SQRT1_2",
        ]),
    ),
    (
        "Comp",
        Group::Items(&[
            "layer(index)",
            "layer(name)",
            "layer(otherLayer, relIndex)",
            "marker",
            "numLayers",
            "activeCamera",
            "width",
            "height",
            "duration",
            "ntscDropFrame",
            "displayStartTime",
            "frameDuration",
            "shutterAngle",
            "shutterPhase",
            "bgColor",
            "pixelAspect",
            "name",
        ]),
    ),
    (
        "Footage",
        Group::Items(&[
            "width",
            "height",
            "duration",
            "frameDuration",
            "ntscDropFrame",
            "pixelAspect",
            "name",
            "sourceText",
            "sourceData",
            "dataValue(dataPath)",
            "dataKeyCount(dataPath)",
            "dataKeyTimes(dataPath, t0 = startTime, t1 = endTime)",
            "dataKeyValues(dataPath, t0 = startTime, t1 = endTime)",
        ]),
    ),
    (
        "Layer",
        Group::Sub(&[
            (
                "Sub-objects",
                &[
                    "source",
                    "sourceRectAtTime(t = time, includeExtents = false)",
                    "effect(name)",
                    "effect(index)",
                    "mask(name)",
                    "mask(index)",
                ],
            ),
            (
                "General",
                &[
                    "width",
                    "height",
                    "index",
                    "parent",
                    "hasParent",
                    "inPoint",
                    "outPoint",
                    "startTime",
                    "hasVideo",
                    "hasAudio",
                    "active",
                    "enabled",
                    "audioActive",
                    "sampleImage(point, radius = [.5, .5], postEffect = true, t = time)",
                ],
            ),
            (
                "Properties",
                &[
                    "anchorPoint",
                    "position",
                    "scale",
                    "rotation",
                    "opacity",
                    "audioLevels",
                    "timeRemap",
                    "marker",
                    "name",
                ],
            ),
            (
                "3D",
                &[
                    "orientation",
                    "rotationX",
                    "rotationY",
                    "rotationZ",
                    "lightTransmission",
                    "castsShadows",
                    "acceptsShadows",
                    "acceptsLights",
                    "ambient",
                    "diffuse",
                    "specular",
                    "specularIntensity",
                    "shininess",
                    "specularShininess",
                    "metal",
                ],
            ),
            (
                "Space Transforms",
                &[
                    "toComp(point, t = time)",
                    "fromComp(point, t = time)",
                    "toWorld(point, t = time)",
                    "fromWorld(point, t = time)",
                    "toCompVec(vec, t = time)",
                    "fromCompVec(vec, t = time)",
                    "toWorldVec(vec, t = time)",
                    "fromWorldVec(vec, t = time)",
                    "fromCompToSurface(point, t = time)",
                ],
            ),
        ]),
    ),
    (
        "Camera",
        Group::Items(&[
            "pointOfInterest",
            "zoom",
            "depthOfField",
            "focusDistance",
            "aperture",
            "blurLevel",
            "irisShape",
            "irisRotation",
            "irisRoundness",
            "irisAspectRatio",
            "irisDiffractionFringe",
            "highlightGain",
            "highlightThreshold",
            "highlightSaturation",
            "active",
        ]),
    ),
    (
        "Light",
        Group::Items(&[
            "pointOfInterest",
            "intensity",
            "color",
            "coneAngle",
            "coneFeather",
            "shadowDarkness",
            "shadowDiffusion",
        ]),
    ),
    (
        "Effect",
        Group::Items(&["active", "param(name)", "param(index)", "name"]),
    ),
    (
        "Path Property",
        Group::Items(&[
            "points(t = time)",
            "inTangents(t = time)",
            "outTangents(t = time)",
            "isClosed()",
            "pointOnPath(percentage = 0.5, t = time)",
            "tangentOnPath(percentage = 0.5, t = time)",
            "normalOnPath(percentage = 0.5, t = time)",
            "createPath(points = [[0,0], [100,0], [100,100], [0,100]], inTangents = [], outTangents = [], is_closed = true)",
        ]),
    ),
    (
        "Property",
        Group::Items(&[
            "value",
            "valueAtTime(t)",
            "velocity",
            "velocityAtTime(t)",
            "speed",
            "speedAtTime(t)",
            "wiggle(freq, amp, octaves = 1, amp_mult = .5, t = time)",
            "temporalWiggle(freq, amp, octaves = 1, amp_mult = .5, t = time)",
            "smooth(width = .2, samples = 5, t = time)",
            "loopIn(type = \"cycle\", numKeyframes = 0)",
            "loopOut(type = \"cycle\", numKeyframes = 0)",
            "loopInDuration(type = \"cycle\", duration = 0)",
            "loopOutDuration(type = \"cycle\", duration = 0)",
            "key(index)",
            "key(markerName)",
            "nearestKey(t)",
            "numKeys",
            "name",
            "active",
            "enabled",
            "propertyGroup(countUp = 1)",
            "propertyIndex",
        ]),
    ),
    ("Key", Group::Items(&["value", "time", "index"])),
    (
        "MarkerKey",
        Group::Items(&[
            "duration",
            "comment",
            "chapter",
            "url",
            "frameTarget",
            "eventCuePoint",
            "cuePointName",
            "parameters",
            "protectedRegion",
        ]),
    ),
    (
        "Project",
        Group::Items(&["fullPath", "bitsPerChannel", "linearBlending"]),
    ),
    (
        "Text",
        Group::Items(&[
            "sourceText",
            "sourceText.style",
            "sourceText.getStyleAt(charIndex, t = time)",
            "sourceText.createStyle()",
            "style.setFont(value, startIndex = 0, numOfCharacters = text.sourceText.length - startIndex)",
            "style.setFontSize(value, startIndex = 0, numOfCharacters = text.sourceText.length - startIndex)",
            "style.setFillColor(value, startIndex = 0, numOfCharacters = text.sourceText.length - startIndex)",
            "style.setStrokeColor(value, startIndex = 0, numOfCharacters = text.sourceText.length - startIndex)",
            "style.setStrokeWidth(value, startIndex = 0, numOfCharacters = text.sourceText.length - startIndex)",
            "style.setTracking(value, startIndex = 0, numOfCharacters = text.sourceText.length - startIndex)",
            "style.setLeading(value, startIndex = 0, numOfCharacters = text.sourceText.length - startIndex)",
            "style.setBaselineShift(value, startIndex = 0, numOfCharacters = text.sourceText.length - startIndex)",
            "style.setFauxBold(value, startIndex = 0, numOfCharacters = text.sourceText.length - startIndex)",
            "style.setFauxItalic(value, startIndex = 0, numOfCharacters = text.sourceText.length - startIndex)",
            "style.setAllCaps(value, startIndex = 0, numOfCharacters = text.sourceText.length - startIndex)",
            "style.setSmallCaps(value, startIndex = 0, numOfCharacters = text.sourceText.length - startIndex)",
            "style.setBaselineOption(value, startIndex = 0, numOfCharacters = text.sourceText.length - startIndex)",
            "style.setText(value)",
            "style.setJustification(value)",
            "style.setApplyFill(value)",
            "style.setApplyStroke(value)",
            "style.setAutoLeading(value)",
        ]),
    ),
];

fn items(ui: &mut Ui, list: &'static [&'static str], chosen: &mut Option<&'static str>) {
    for item in list {
        if ui.button(*item).clicked() {
            *chosen = Some(item);
            ui.close();
        }
    }
}

/// The menu's contents; `chosen` gets the item clicked.
pub(crate) fn ui(ui: &mut Ui, chosen: &mut Option<&'static str>) {
    for (name, group) in MENU {
        match group {
            Group::Items(list) => common::submenu(ui, name, &mut |ui| items(ui, list, chosen)),
            Group::Sub(subs) => common::submenu(ui, name, &mut |ui| {
                for (sub, list) in subs.iter() {
                    common::submenu(ui, sub, &mut |ui| items(ui, list, chosen));
                }
            }),
        }
    }
}

#[cfg(test)]
pub(crate) fn groups() -> Vec<(&'static str, usize)> {
    MENU.iter()
        .map(|(n, g)| {
            let count = match g {
                Group::Items(l) => l.len(),
                Group::Sub(s) => s.iter().map(|(_, l)| l.len()).sum(),
            };
            (*n, count)
        })
        .collect()
}
