//! What a command says when there is nothing for it to do.
//!
//! A menu item is greyed then, but its key works all the same, and a press that shows nothing
//! looks like a fault of BAE's. [`missing`] knows what each command needs before it begins;
//! where a command finds out later that the selection is not of its kind, it calls [`say`].
//! What nothing takes at all, the shell says ([`is_quiet`] apart).

use bae_model::{PrimPath, Stage};
use bae_motion::query;
use bae_ui::action::ids::NOTICE;
use bae_ui::{Actions, Invocation, PanelContext};
use serde_json::json;

use crate::actions::ids;
use crate::common;
use crate::session::{Session, SharedSession};

pub(crate) const NO_COMP: &str = "Open a composition first.";
pub(crate) const NO_LAYER: &str = "Select a layer first.";
pub(crate) const LOCKED: &str = "The selected layers are locked. Unlock them first.";
pub(crate) const TWO_LAYERS: &str = "Select two or more layers first.";
pub(crate) const NO_KEYS: &str = "Select keyframes first.";
pub(crate) const TWO_KEYS: &str = "Select two or more keyframes first.";
pub(crate) const NO_PROPERTY: &str = "Select a property in the Timeline first.";
pub(crate) const NO_FOOTAGE: &str = "Select footage in the Project panel first.";
pub(crate) const NO_LAYERED: &str = "Select footage of a Photoshop file with layers first.";
pub(crate) const NO_ITEM: &str = "Select items in the Project panel first.";
pub(crate) const NO_RENDER_ITEM: &str = "Select a render item first.";
pub(crate) const OF_LAYERS: &str = "This works on layers. Click the Timeline first.";
pub(crate) const NOTHING_TO_COPY: &str = "Nothing is selected that can be copied.";
pub(crate) const DOES_NOT_FIT: &str = "What was copied cannot be pasted here.";
pub(crate) const ONLY_SOUND: &str = "Audio layers take audio effects only.";
pub(crate) const NO_KEYS_COPIED: &str = "Copy keyframes first.";
pub(crate) const SCALE_KEYS: &str = "Select two Scale keyframes of one layer first.";
pub(crate) const NO_TIME: &str =
    "This layer has no time to remap. Only video, audio, image sequences and pre-comps have.";
pub(crate) const NO_BLENDING: &str =
    "Frame blending works on video, image sequences and pre-comps only.";
pub(crate) const NO_TEXT: &str = "Select a text layer first.";
pub(crate) const NO_ANIMATOR: &str = "The text has no animator yet.";
pub(crate) const NO_AXES: &str = "The fonts of the selected text have no such axis.";
pub(crate) const NO_SOURCE: &str = "The selected layer has no source to open.";
pub(crate) const NOT_OPENED: &str = "Cameras and lights cannot be opened in the Layer panel.";
pub(crate) const NO_ROI: &str = "Draw a region of interest first.";
pub(crate) const CAMERA_AND_LAYER: &str = "Select one camera and one other layer first.";
pub(crate) const SELECT_CAMERA: &str = "Select a camera first.";
pub(crate) const SELECT_LIGHT: &str = "Select a spot or parallel light first.";
pub(crate) const NO_CAMERA: &str = "The composition has no camera.";
pub(crate) const WORK_AREA_EMPTY: &str = "There are no layers in the work area.";
pub(crate) const NOTHING_SHOWN: &str = "The selected layers show nothing at the current time.";
pub(crate) const NO_SWITCH: &str = "The selected layers do not have this switch.";
pub(crate) const NO_MASK: &str = "The selected layers have no masks.";
pub(crate) const TAKES_NO_MASK: &str = "The selected layers cannot have masks.";
pub(crate) const SELECT_MASK: &str = "Select a mask first.";
pub(crate) const MASK_IS_LOCKED: &str =
    "This mask is locked. Click the lock at the left of its row first.";
pub(crate) const SELECT_PATH: &str = "Select a mask path or a shape path first.";
pub(crate) const SELECT_SHAPE: &str = "Select shapes in the layer's contents first.";
pub(crate) const SELECT_GROUP: &str = "Select a shape group first.";
pub(crate) const SELECT_VERTEX: &str = "Select one vertex of a path first.";
pub(crate) const NOT_ANIMATED: &str = "The selected properties cannot have keyframes.";
pub(crate) const NO_EXPRESSION: &str = "The selection has no expression.";
pub(crate) const NO_ERRORS: &str = "No expression has an error.";
pub(crate) const NO_PROXY: &str = "The selected items have no proxy.";
pub(crate) const NOT_REMEMBERED: &str = "Remember an interpretation first.";
pub(crate) const NO_MARKERS: &str = "The selected layers have no markers.";
pub(crate) const NO_SOURCE_MARKERS: &str = "The selected layers have no source with markers.";
pub(crate) const MARKERS_LOCKED: &str = "The composition's markers are locked.";
pub(crate) const NO_SETTINGS: &str = "Select one solid, adjustment layer, camera or light first.";
pub(crate) const NOT_3D: &str = "Select a 3D layer first.";
pub(crate) const NO_MODEL: &str = "The selected layers have no 3D model with this in it.";
pub(crate) const NOT_REPLACED: &str = "Select a layer, and in the Project panel what replaces it.";
pub(crate) const NOT_TRACKED: &str = "This property cannot be tracked.";
pub(crate) const NO_VIDEO: &str = "Select a video layer first.";
pub(crate) const NO_PICTURE: &str = "The selected layers have no picture for this.";
pub(crate) const NO_PROPERTIES: &str =
    "Select properties or effects of one layer first, in the Timeline or in Effect Controls.";
pub(crate) const NO_DATA: &str = "Select a data layer first.";
pub(crate) const NO_VECTOR: &str = "Select a vector artwork layer first.";
pub(crate) const NO_PS_TEXT: &str = "Select a Photoshop text layer first.";
pub(crate) const NOT_ESSENTIAL: &str =
    "The selected property cannot be added to Essential Graphics.";
pub(crate) const NO_LAYER_STYLE: &str = "The selected layers do not take this layer style.";
pub(crate) const NOT_ON_CLIPBOARD: &str = "The frame was not copied to the clipboard: {error}";
pub(crate) const NOT_WRITTEN: &str = "The file could not be written: {error}";
pub(crate) const NO_GUIDES: &str = "This is not a guide file.";
pub(crate) const STROKE_LOST: &str = "The stroke was not saved: {error}";
pub(crate) const NO_SOUND_DEVICE: &str = "There is no sound output device: {error}";
pub(crate) const NO_LOG: &str = "The render log could not be written: {error}";
pub(crate) const NO_ITEM_FILE: &str = "The selected item has no file.";

/// What a command cannot do without.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Need {
    /// An open composition.
    Comp,
    /// A selected layer, or a selected keyframe's, that is not locked.
    Layers,
    /// Two of them.
    TwoLayers,
    Keys,
    TwoKeys,
    /// A selected property.
    Property,
    /// A selected Project panel item.
    Footage,
    /// A composition Composition Settings can show: the open one, or the Project panel's.
    Settings,
    /// Something selected that Copy takes.
    Copied,
}

/// What `inv` needs; None: nothing, or it says itself what is missing.
fn need(inv: &Invocation) -> Option<Need> {
    use Need::*;
    // A script says which layer or footage.
    if inv.params.get("layer").is_some() || inv.params.get("item").is_some() {
        return None;
    }
    Some(match inv.id.as_str() {
        ids::NEW_LAYER
        | ids::NEW_3D_SHAPE
        | ids::PLAY
        | ids::PREVIEW_AUDIO
        | ids::SAVE_PREVIEW
        | ids::WORK_AREA_START
        | ids::WORK_AREA_END
        | ids::WORK_AREA_TO_SELECTION
        | ids::TRIM_COMP
        | ids::ADD_TO_RENDER_QUEUE
        | ids::SAVE_FRAME_AS
        | ids::PRE_RENDER
        | ids::SET_POSTER_TIME
        | ids::MINI_FLOW
        | ids::COMP_FLOWCHART
        | ids::GO_TO_TIME
        | ids::ADD_MARKER
        | ids::ADD_MARKER_DIALOG
        | ids::SET_COMP_MARKER
        | ids::CREATE_INTRO
        | ids::CREATE_OUTRO
        | ids::PROTECT_WORK_AREA
        | ids::LIFT_WORK_AREA
        | ids::EXTRACT_WORK_AREA
        | ids::SHOW_ALL_VIDEO
        | ids::UNLOCK_ALL_LAYERS
        | ids::REVEAL_COMP_IN_PROJECT
        | ids::CROP_TO_ROI
        | ids::REVEAL
        | ids::PASTE
        | ids::PASTE_REVERSED
        | ids::PASTE_AT_TIME
        | ids::SELECT_ALL => Comp,
        ids::DUPLICATE
        | ids::SPLIT
        | ids::MOVE_IN
        | ids::MOVE_OUT
        | ids::TRIM_IN
        | ids::TRIM_OUT
        | ids::STRETCH_IN
        | ids::STRETCH_OUT
        | ids::IN_TO_COMP_START
        | ids::OUT_TO_COMP_END
        | ids::ORDER
        | ids::BLENDING_MODE
        | ids::BLENDING_MODE_STEP
        | ids::TRACK_MATTE
        | ids::HIDE_OTHER_VIDEO
        | ids::TIME_REMAP
        | ids::TIME_REVERSE
        | ids::FREEZE_FRAME
        | ids::FREEZE_LAST
        | ids::TIME_STRETCH
        | ids::TRANSFORM_DIALOG
        | ids::FLIP_HORIZONTAL
        | ids::FLIP_VERTICAL
        | ids::RESET_TRANSFORM
        | ids::CENTER_ANCHOR
        | ids::CENTER_IN_VIEW
        | ids::FIT_TO_COMP
        | ids::FIT_TO_COMP_WIDTH
        | ids::FIT_TO_COMP_HEIGHT
        | ids::FRAME_BLENDING
        | ids::SAMPLING
        | ids::LABEL
        | ids::SELECT_LABEL_GROUP
        | ids::SEPARATE_DIMENSIONS
        | ids::AUTO_ORIENT
        | ids::PRE_COMPOSE
        | ids::TOGGLE_KEY
        | ids::ANIMATE_TEXT
        | ids::ADD_TEXT_SELECTOR
        | ids::REMOVE_ALL_TEXT_ANIMATORS
        | ids::TEXT_ORIENTATION
        | ids::LOCK_MARKERS
        | ids::UPDATE_MARKERS
        | ids::DELETE_ALL_MARKERS
        | ids::ENABLE_EXPRESSIONS
        | ids::DISABLE_EXPRESSIONS
        | ids::CROP_TO_LAYERS
        | ids::WARP_STABILIZER
        | ids::TRACK_CAMERA
        | ids::TRACK_MOTION
        | ids::OPEN_LAYER
        | ids::OPEN_LAYER_SOURCE
        | ids::OPEN_SOURCE
        | ids::REVEAL_SOURCE_IN_PROJECT
        | ids::REVEAL_IN_FLOWCHART
        | ids::TOGGLE_CASTS_SHADOWS
        | ids::FOCUS_TO_POI
        | ids::LINK_FOCUS_TO_LAYER
        | ids::SET_FOCUS_TO_LAYER
        | ids::ORBIT_NULL
        | ids::CONTROL_LIGHT
        | ids::STEREO_RIG
        | ids::APPLY_PRESET => Layers,
        ids::LAYER_SWITCH => Layers,
        // (Shift+Alt and the like: every layer of the comp and of those in it.)
        ids::QUALITY if inv.params["nested"] != true => Layers,
        crate::effects::APPLY
        | crate::effects::LAST_EFFECT
        | crate::effects::LAST_PRESET
        | crate::effects::REMOVE_ALL => Layers,
        ids::SEQUENCE_LAYERS => TwoLayers,
        ids::EASE
        | ids::TOGGLE_HOLD
        | ids::SELECT_KEY_LABEL_GROUP
        | ids::KEY_INTERPOLATION
        | ids::KEY_VELOCITY => Keys,
        ids::REVERSE_KEYS => TwoKeys,
        ids::COMP_SETTINGS => Settings,
        ids::COPY | ids::CUT | ids::COPY_WITH_LINKS | ids::COPY_WITH_RELATIVE_LINKS => Copied,
        ids::SET_KEYFRAME | ids::ADD_EXPRESSION | ids::CONVERT_EXPRESSION => Property,
        ids::ADD_FOOTAGE_TO_COMP
        | ids::NEW_COMP_FROM_SELECTION
        | ids::INTERPRET_FOOTAGE
        | ids::INTERPRET_FOOTAGE_PROXY
        | ids::REMEMBER_INTERPRETATION
        | ids::APPLY_INTERPRETATION
        | ids::RELOAD_FOOTAGE
        | ids::FIND_MODEL_PICTURES
        | ids::SET_PROXY_FILE
        | ids::SET_PROXY_NONE => Footage,
        id if crate::masks::is_mask_action(id) => Layers,
        _ => return None,
    })
}

/// Commands that may come to nothing without a word, as in AE: Esc, and the arrow keys and
/// Delete with nothing selected.
const QUIET: &[&str] = &[
    ids::CANCEL_PREVIEW,
    ids::DELETE,
    ids::DESELECT_ALL,
    crate::tools::ids::NUDGE,
];

/// Whether nothing is said when nothing takes the command `id`.
pub fn is_quiet(id: &str) -> bool {
    QUIET.contains(&id)
}

/// The layers a command works on, locked ones too.
fn meant(stage: &Stage, s: &Session) -> Vec<PrimPath> {
    if !s.selected_layers.is_empty() {
        return s.selected_layers.clone();
    }
    let keys = s.selected_keys.iter();
    keys.filter_map(|k| query::owning_layer(stage, &k.path))
        .collect()
}

/// What `inv` cannot begin without.
pub(crate) fn missing(
    cx: &PanelContext<'_>,
    session: &SharedSession,
    inv: &Invocation,
) -> Option<&'static str> {
    let need = need(inv)?;
    let stage = cx.stage;
    if need == Need::Settings {
        let target = crate::actions::settings_target(cx, session);
        return target.is_none().then_some(NO_COMP);
    }
    let comp = common::active_comp(stage, session);
    if comp.is_some() && crate::masks::has_selected(stage, session, &inv.id) {
        return None;
    }
    let s = session.lock();
    if need == Need::Footage {
        let into_comp = inv.id == ids::ADD_FOOTAGE_TO_COMP && comp.is_none();
        let none = s.selected_items.is_empty().then_some(NO_FOOTAGE);
        return none.or(into_comp.then_some(NO_COMP));
    }
    if need == Need::Copied {
        let any = !s.selected_keys.is_empty()
            || !s.selected_props.is_empty()
            || !s.selected_groups.is_empty()
            || !s.selected_layers.is_empty();
        return (comp.is_none() || !any).then_some(NOTHING_TO_COPY);
    }
    if comp.is_none() {
        return Some(NO_COMP);
    }
    match need {
        Need::Keys => s.selected_keys.is_empty().then_some(NO_KEYS),
        Need::TwoKeys => (s.selected_keys.len() < 2).then_some(TWO_KEYS),
        Need::Property => s.selected_props.is_empty().then_some(NO_PROPERTY),
        Need::Layers => no_layer(stage, &s, while_locked(inv)),
        Need::TwoLayers => {
            let free = |l: &&PrimPath| !query::is_locked(stage, l);
            let few = meant(stage, &s).iter().filter(free).count() < 2;
            few.then_some(TWO_LAYERS)
        }
        Need::Comp | Need::Settings | Need::Footage | Need::Copied => None,
    }
}

/// No layer is selected, or none that may be changed (`locked`: those may be).
fn no_layer(stage: &Stage, s: &Session, locked: bool) -> Option<&'static str> {
    let layers = meant(stage, s);
    if layers.is_empty() {
        return Some(NO_LAYER);
    }
    // (What is selected in a locked layer: its command says so, with the layer's name.)
    let may = locked || !s.selected_groups.is_empty();
    let all = !may && layers.iter().all(|l| query::is_locked(stage, l));
    all.then_some(LOCKED)
}

/// Why Copy or Paste (`id`) found nothing that it takes, although something is selected or was
/// copied.
pub(crate) fn not_taken(stage: &Stage, s: &Session, id: &str) -> &'static str {
    let fits = match id {
        ids::COPY => NOTHING_TO_COPY,
        _ => DOES_NOT_FIT,
    };
    no_layer(stage, s, false).unwrap_or(fits)
}

/// Whether `inv` has what it needs; else says what is missing.
pub(crate) fn can_begin(cx: &PanelContext<'_>, session: &SharedSession, inv: &Invocation) -> bool {
    let why = missing(cx, session, inv);
    if let Some(why) = why {
        say(cx, &inv.id, why);
    }
    why.is_none()
}

/// Commands that work on locked layers, too.
fn while_locked(inv: &Invocation) -> bool {
    match inv.id.as_str() {
        ids::ORDER
        | ids::OPEN_LAYER
        | ids::OPEN_LAYER_SOURCE
        | ids::OPEN_SOURCE
        | ids::REVEAL_SOURCE_IN_PROJECT
        | ids::REVEAL_IN_FLOWCHART
        | ids::CROP_TO_LAYERS => true,
        ids::LAYER_SWITCH => inv.params["switch"] == "locked",
        _ => false,
    }
}

/// Says in the window, and in the log, why `command` did nothing. (The window says the same
/// thing once, however often a key repeats.)
pub(crate) fn say(cx: &PanelContext<'_>, command: &str, why: &str) {
    tell(cx.resources.get::<Actions>(), command, why, "");
}

/// [`say`] of a failure, from any thread: `{error}` in the text is `error`.
pub(crate) fn tell(actions: Option<&Actions>, command: &str, why: &str, error: &str) {
    let log = format!("{command}: {}", why.replace("{error}", error));
    match actions {
        Some(actions) => {
            let text = bae_ui::tr(why).replace("{error}", error);
            let params = json!({ "text": text, "log": log });
            actions.send(Invocation::with_params(NOTICE, params));
        }
        None => tracing::info!("{log}"),
    }
}

pub(crate) const ZH: &[(&str, &str)] = &[
    (NO_COMP, "请先打开一个合成。"),
    (NO_LAYER, "请先选中图层。"),
    (LOCKED, "选中的图层已锁定，请先解锁。"),
    (TWO_LAYERS, "请先选中两个或更多图层。"),
    (NO_KEYS, "请先选中关键帧。"),
    (TWO_KEYS, "请先选中两个或更多关键帧。"),
    (NO_PROPERTY, "请先在时间轴里选中属性。"),
    (NO_FOOTAGE, "请先在项目面板里选中素材。"),
    (NO_ITEM, "请先在项目面板里选中素材或合成。"),
    (NO_RENDER_ITEM, "请先选中渲染项。"),
    (OF_LAYERS, "这个命令用在图层上，请先点一下时间轴。"),
    (NOTHING_TO_COPY, "没有选中可以复制的内容。"),
    (DOES_NOT_FIT, "复制的内容不能粘贴到这里。"),
    (ONLY_SOUND, "音频图层只能用音频效果。"),
    (NO_KEYS_COPIED, "请先复制关键帧。"),
    (SCALE_KEYS, "请先选中同一图层的两个缩放关键帧。"),
    (
        NO_TIME,
        "这个图层没有时间可以重映射，只有视频、音频、序列和预合成可以。",
    ),
    (NO_BLENDING, "帧混合只对视频、序列和预合成起作用。"),
    (NO_TEXT, "请先选中文字图层。"),
    (NO_ANIMATOR, "文字还没有动画制作工具。"),
    (NO_AXES, "选中文字的字体没有这个可变轴。"),
    (NO_SOURCE, "选中的图层没有可以打开的源。"),
    (NOT_OPENED, "摄像机和灯光不能在图层面板里打开。"),
    (NO_ROI, "请先画出目标区域。"),
    (CAMERA_AND_LAYER, "请先选中一台摄像机和另一个图层。"),
    (SELECT_CAMERA, "请先选中摄像机。"),
    (SELECT_LIGHT, "请先选中聚光灯或平行光。"),
    (NO_CAMERA, "合成里没有摄像机。"),
    (WORK_AREA_EMPTY, "工作区里没有图层。"),
    (NOTHING_SHOWN, "选中的图层在当前时间没有画面。"),
    (NO_SWITCH, "选中的图层没有这个开关。"),
    (NO_MASK, "选中的图层没有蒙版。"),
    (TAKES_NO_MASK, "选中的图层不能加蒙版。"),
    (SELECT_MASK, "请先选中蒙版。"),
    (MASK_IS_LOCKED, "这个蒙版锁着，先点它那一行左边的锁。"),
    (SELECT_PATH, "请先选中蒙版路径或形状路径。"),
    (SELECT_SHAPE, "请先在图层的内容里选中形状。"),
    (SELECT_GROUP, "请先选中形状组。"),
    (SELECT_VERTEX, "请先选中路径上的一个顶点。"),
    (NOT_ANIMATED, "选中的属性不能加关键帧。"),
    (NO_EXPRESSION, "选中的内容里没有表达式。"),
    (NO_ERRORS, "没有出错的表达式。"),
    (NO_PROXY, "选中的素材没有代理。"),
    (NOT_REMEMBERED, "请先记住一个素材的解释。"),
    (NO_MARKERS, "选中的图层没有标记。"),
    (NO_SOURCE_MARKERS, "选中的图层没有带标记的源。"),
    (MARKERS_LOCKED, "合成的标记已锁定。"),
    (NO_SETTINGS, "请先选中一个纯色、调整图层、摄像机或灯光。"),
    (NOT_3D, "请先选中三维图层。"),
    (NO_MODEL, "选中的图层里没有带这些内容的三维模型。"),
    (
        NOT_REPLACED,
        "请选中一个图层，再在项目面板里选中用来替换的素材。",
    ),
    (NOT_TRACKED, "这个属性不能跟踪。"),
    (NO_VIDEO, "请先选中视频图层。"),
    (NO_PICTURE, "选中的图层没有可以用的画面。"),
    (
        NO_PROPERTIES,
        "请先在时间轴或效果控件里选中一个图层的属性或效果。",
    ),
    (NO_DATA, "请先选中数据图层。"),
    (NO_VECTOR, "请先选中矢量图层。"),
    (NO_PS_TEXT, "请先选中 Photoshop 文字图层。"),
    (NOT_ESSENTIAL, "选中的属性不能加到基本图形。"),
    (NO_LAYER_STYLE, "选中的图层用不了这个图层样式。"),
    (NOT_ON_CLIPBOARD, "没能把这一帧复制到剪贴板：{error}"),
    (NOT_WRITTEN, "没能写入文件：{error}"),
    (NO_GUIDES, "这不是参考线文件。"),
    (STROKE_LOST, "这一笔没有保存：{error}"),
    (NO_SOUND_DEVICE, "没有可用的声音输出设备：{error}"),
    (NO_LOG, "渲染日志没能写入：{error}"),
    (NO_ITEM_FILE, "选中的项目没有对应的文件。"),
    (NO_LAYERED, "先选中有图层的 Photoshop 文件素材。"),
];
