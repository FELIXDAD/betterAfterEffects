// What After Effects' objects have that BAE's do not, or cannot set (AE
// 26.2.1's own lists, `reflect.properties`). Setting such a member stops the
// script with an error when the picture, the sound or the project would come
// out different without it; one that changes none of these is kept for the
// script to read (KEPT), with a line in its report.
(function (g) {
  "use strict";
  // For each class the members a script may set, then those it may only read.
  var MEMBERS = {
    Application: [
      "disableRendering disableScriptingProgressDialog exitAfterLaunchAndEval exitCode " +
        "reportErrorOnMissingFrame saveProjectOnCrash",
      "activeViewer appName areToolTipsEnabled availableGPUAccelTypes buildName buildNumber ccUserGuid " +
        "effects fonts getAllowedAppThemes getAppTheme getUseReducedContrast internalEffects " +
        "isAnalyticsEnabled isBeta isProfessionalVersion isRenderEngine isStagingEnvironment isUISuppressed " +
        "isWatchFolder isoLanguage language memoryInUse preferences project settings version",
    ],
    Project: [
      "bitsPerChannel colorManagementSystem compensateForSceneReferredProfiles displayStartFrame " +
        "expressionEngine feetFramesFilmType footageTimecodeDisplayStartType framesCountType " +
        "framesUseFeetFrames gpuAccelType linearBlending linearizeWorkingSpace lutInterpolationMethod " +
        "ocioConfigurationFile timeDisplayType toolType transparencyGridThumbnails workingGamma workingSpace " +
        "xmpPacket",
      "activeItem dirty file items numItems renderQueue revision rootFolder selection usedFonts",
    ],
    CompItem: [
      "bgColor comment counters displayStartFrame displayStartTime draft3d dropFrame duration frameBlending " +
        "frameDuration frameRate frameTime height hideShyLayers label motionBlur " +
        "motionBlurAdaptiveSampleLimit motionBlurSamplesPerFrame motionGraphicsTemplateName name parentFolder " +
        "pixelAspect preserveNestedFrameRate preserveNestedResolution renderer resolutionFactor selected " +
        "shutterAngle shutterPhase time useProxy width workAreaDuration workAreaStart",
      "activeCamera dynamicLinkGUID footageMissing guides hasAudio hasVideo id isMediaReplacementCompatible " +
        "layers markerProperty motionGraphicsTemplateControllerCount numLayers proxySource renderers " +
        "selectedLayers selectedProperties typeName usedIn",
    ],
    FootageItem: [
      "comment duration frameDuration frameRate frameTime height label name parentFolder pixelAspect " +
        "selected time useProxy width",
      "dynamicLinkGUID file footageMissing guides hasAudio hasVideo id isMediaReplacementCompatible " +
        "mainSource proxySource typeName usedIn",
    ],
    FolderItem: [
      "comment label name parentFolder selected",
      "dynamicLinkGUID guides id items numItems typeName",
    ],
    FileSource: [
      "alphaMode conformFrameRate fieldSeparationType highQualityFieldSeparation invertAlpha loop " +
        "premulColor removePulldown",
      "displayFrameRate file hasAlpha isStill missingFootagePath nativeFrameRate",
    ],
    SolidSource: [
      "alphaMode color conformFrameRate fieldSeparationType highQualityFieldSeparation invertAlpha loop " +
        "premulColor removePulldown",
      "displayFrameRate hasAlpha isStill nativeFrameRate",
    ],
    PlaceholderSource: [
      "alphaMode conformFrameRate fieldSeparationType highQualityFieldSeparation invertAlpha loop " +
        "premulColor removePulldown",
      "displayFrameRate hasAlpha isStill nativeFrameRate",
    ],
    AVLayer: [
      "adjustmentLayer audioEnabled autoOrient blendingMode collapseTransformation comment effectsActive " +
        "enabled environmentLayer frameBlendingType guideLayer inPoint label lightSource lightType locked " +
        "motionBlur name outPoint parent preserveTransparency quality samplingQuality selected shy solo " +
        "startTime stretch threeDLayer threeDPerChar timeRemapEnabled trackMatteType",
      "active audioActive canSetCollapseTransformation canSetEnabled canSetTimeRemapEnabled containingComp " +
        "elided frameBlending guides hasAudio hasTrackMatte hasVideo height id index isEffect isMask " +
        "isModified isNameFromSource isNameSet isTrackMatte matchName nullLayer numProperties parentProperty " +
        "propertyDepth propertyType selectedProperties source time trackMatteLayer width",
    ],
    CameraLayer: [
      "adjustmentLayer autoOrient comment enabled environmentLayer inPoint label lightSource lightType " +
        "locked name outPoint parent selected shy solo startTime stretch",
      "active canSetEnabled containingComp elided guides hasVideo id index isEffect isMask isModified " +
        "isNameSet matchName nullLayer numProperties parentProperty propertyDepth propertyType " +
        "selectedProperties time",
    ],
    LightLayer: [
      "adjustmentLayer autoOrient comment enabled environmentLayer inPoint label lightSource lightType " +
        "locked name outPoint parent selected shy solo startTime stretch",
      "active canSetEnabled containingComp elided guides hasVideo id index isEffect isMask isModified " +
        "isNameSet matchName nullLayer numProperties parentProperty propertyDepth propertyType " +
        "selectedProperties time",
    ],
    PropertyGroup: [
      "enabled name selected",
      "active canSetEnabled elided isEffect isMask isModified matchName numProperties parentProperty " +
        "propertyDepth propertyIndex propertyType",
    ],
    Property: [
      "dimensionsSeparated enabled expression expressionEnabled name propertyParameters selected " +
        "separationDimension separationLeader valueText",
      "active alternateSource canSetAlternateSource canSetEnabled canSetExpression canVaryOverTime elided " +
        "essentialPropertySource expressionError hasMax hasMin isDropdownEffect isEffect isMask isModified " +
        "isSeparationFollower isSeparationLeader isSpatial isTimeVarying matchName maxValue minValue numKeys " +
        "parentProperty propertyDepth propertyIndex propertyType propertyValueType selectedKeys unitsText " +
        "value",
    ],
    RenderQueue: [
      "queueNotify",
      "canQueueInAME firstError items lastError numItems rendering",
    ],
    RenderQueueItem: [
      "comment logType queueItemNotify render skipFrames timeSpanDuration timeSpanStart",
      "comp elapsedSeconds numOutputModules outputModules startTime status templates",
    ],
    OutputModule: [
      "file includeSourceXMP postRenderAction",
      "name templates",
    ],
    Viewer: [
      "activeViewIndex maximized",
      "active type views",
    ],
    MaskPropertyGroup: ["enabled", ""],
    TextDocument: [
      "boxAutoFitPolicy boxFirstBaselineAlignment boxFirstBaselineAlignmentMinimum boxInsetSpacing " +
        "boxOverflow boxVerticalAlignment fontObject",
      "allCaps baselineLocs boxText composedLineCount fontFamily fontLocation fontStyle paragraphCount " +
        "pointText smallCaps subscript superscript",
    ],
  };
  // What a member says that BAE has no setting for; setting that is fine.
  var STANDS = {
    "FileSource.loop": 1, "FileSource.removePulldown": 5813, "FileSource.fieldSeparationType": 5613,
    "Project.workingGamma": 2.4, "Project.compensateForSceneReferredProfiles": true,
    "Project.colorManagementSystem": 0, "Project.lutInterpolationMethod": 0,
    "Project.ocioConfigurationFile": "ACES 1.2",
  };
  // Settings of After Effects' own windows, dialogs, logs and files: what
  // they say until a script sets them.
  var KEPT = {
    "Application.disableRendering": false, "Application.disableScriptingProgressDialog": false,
    "Application.exitAfterLaunchAndEval": true, "Application.exitCode": 0,
    "Application.reportErrorOnMissingFrame": false, "Application.saveProjectOnCrash": true,
    "Project.feetFramesFilmType": 2413, "Project.footageTimecodeDisplayStartType": 2212,
    "Project.framesCountType": 2612, "Project.framesUseFeetFrames": false, "Project.gpuAccelType": 1816, "Project.toolType": 9012,
    "Project.transparencyGridThumbnails": false, "Project.xmpPacket": undefined,
    "CompItem.counters": false,
    "RenderQueue.queueNotify": false, "OutputModule.includeSourceXMP": false,
    "Viewer.activeViewIndex": 0, "Viewer.maximized": false,
  };

  function find(o, name) {
    for (; o; o = Object.getPrototypeOf(o)) {
      var d = Object.getOwnPropertyDescriptor(o, name);
      if (d) return d;
    }
  }
  function same(a, b) {
    if (Array.isArray(a) && Array.isArray(b))
      return a.length === b.length && !a.some(function (x, i) { return x !== b[i]; });
    return a === b;
  }
  function complete(owner, cls, names, refuse) {
    names.split(" ").forEach(function (name) {
      if (!name) return;
      var d = find(owner, name), stands = STANDS[cls + "." + name];
      if (d && (d.set || !d.get)) return;
      var get = d ? d.get : function () { return stands; }, member = cls + "." + name;
      var only = member in KEPT;
      if (only) get = function () { return kept.get(this, member, KEPT[member]); };
      Object.defineProperty(owner, name, {
        configurable: true,
        enumerable: d ? d.enumerable : false,
        get: get,
        set: function (v) {
          if (ENUMS[member] && ENUMS[member].indexOf(v) < 0)
            throw new Error("After Effects error: Unable to set \u201c" + name + "\u201d. The enum is of the incorrect type.");
          if (only) kept.set(this, member, v);
          else refuse(member, name, v, this, get);
        },
      });
    });
  }
  // The values kept, by member and the object they were written on: many of
  // these are a new JavaScript object each time a script asks for them.
  var values = {}, told = {}, log = g.console.log;
  function keyOf(o, member) {
    var key = member + "|" + (o._id || "") + "|" + (o._index || 0);
    for (; o; o = o._parent) key += "|" + (o._p || o._path || o._m || "");
    return key;
  }
  var kept = g.__kept = {
    get: function (o, member, or) {
      var key = keyOf(o, member);
      return key in values ? values[key] : or;
    },
    set: function (o, member, v) {
      values[keyOf(o, member)] = v;
      // Once for each member.
      if (told[member]) return;
      told[member] = true;
      log(member + (g.app.isoLanguage === "zh_CN"
        ? "：BAE 没有这项设置，写入的值只留给脚本自己读，不影响结果。"
        : ": BAE has no such setting; the value is only kept for the script to read, the result is the same."));
    },
  };
  function readOnly(member, name) {
    throw new Error("After Effects error: Unable to set \u201c" + name + "\u201d. It is a readOnly attribute.");
  }
  function notYet(member, name, v, self, get) {
    if (!same(v, get.call(self))) throw new Error("Setting " + member + " is not supported by BAE scripting yet");
  }
  // Frames counted from 1 (a display setting): the same one by two names.
  Object.defineProperty(g.app.project, "displayStartFrame", {
    configurable: true, enumerable: true,
    get: function () { return this.framesCountType === 2613 ? 1 : 0; },
    set: function (v) {
      if (v !== 0 && v !== 1) throw new Error("After Effects error: Unable to set \u201cdisplayStartFrame\u201d. Value " + v + " out of range 0 to 1.");
      this.framesCountType = v ? 2613 : 2612;
    }
  });
  var ENUMS = {
    "Project.framesCountType": [2612, 2613, 2614], "Project.feetFramesFilmType": [2412, 2413],
    "Project.footageTimecodeDisplayStartType": [2212, 2213]
  };
  // One object each, with its members on itself.
  var single = { Application: g.app, Project: g.app.project, RenderQueue: g.app.project.renderQueue };
  Object.keys(MEMBERS).forEach(function (cls) {
    var owner = single[cls] || g[cls].prototype;
    complete(owner, cls, MEMBERS[cls][0], notYet);
    complete(owner, cls, MEMBERS[cls][1], readOnly);
  });
})(globalThis);
