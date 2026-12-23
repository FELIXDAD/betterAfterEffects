#!/usr/bin/env python3
"""Writes docs/spec/aex-interface.tsv: the names of everything AE's interface has
for a plug-in (only a newer SDK changes it). And target/aex-interface-bae.tsv: the
same, and for each whether BAE's runner has it and whether it was compared with AE.

    cargo test -p bae-aex-runner --lib interface::list -- --ignored --nocapture > suites.txt
    python3 gen/interface.py <after-effects-sys dir> suites.txt

What was compared is in gen/measured.tsv, by hand: group, owner, name (`*`: all of
the owner's), and where it says what AE does.
"""
import collections
import pathlib
import re
import sys

here = pathlib.Path(__file__).resolve().parent
crate = here.parent
bindings = (pathlib.Path(sys.argv[1]) / "bindings_macos.rs").read_text()
suites = pathlib.Path(sys.argv[2]).read_text()

# The runner's own code, without its tests and comments.
code = ""
for folder in (crate / "src", crate.parent / "bae-aex-host" / "src", crate.parent / "bae-aex" / "src"):
    for path in sorted(folder.rglob("*.rs")):
        if path.name in ("suite_table.rs", "interface.rs"):
            continue
        text = path.read_text().split("\n#[cfg(test)]\nmod tests")[0].split("\n#[cfg(test)]\npub(crate) mod tests")[0]
        code += re.sub(r"//.*", "", text)
missing = set(re.findall(r"missing!\((?:\w+\.)*(\w+)\)", code))
words = set(re.findall(r"\w+", code))


def constants(prefix, leave=()):
    """`pub const PREFIX_NAME` in the order of the header, without counts and ends."""
    names = re.findall(rf"^pub const ({prefix}\w+): \w+ = ", bindings, re.M)
    seen = []
    for n in names:
        tail = n[len(prefix):]
        if n not in seen and not re.match(r"(NUM|RESERVED|UNUSED|LAST|BEGIN$|END$|NONE$|BOGUS)", tail) and n not in leave:
            seen.append(n)
    return seen


def fields(struct):
    m = re.search(rf"^pub (?:struct|union) {struct} \{{\n(.*?)^\}}", bindings, re.M | re.S)
    names = re.findall(r"^    pub (\w+):", m.group(1), re.M)
    return [n for n in names if not re.match(r"(_|reserved|unused|pad|dummy|bitfield)", n, re.I)]


rows = []
for prefix, group in [
    ("PF_Cmd_", "command"),
    ("PF_Param_", "parameter type"),
    ("PF_ParamFlag_", "parameter flag"),
    ("PF_PUI_", "parameter UI flag"),
    ("PF_ValueDisplayFlag_", "parameter display flag"),
    ("PF_OutFlag_", "out_flags"),
    ("PF_OutFlag2_", "out_flags2"),
    ("PF_InFlag_", "in_flags"),
    ("PF_Event_", "event"),
    ("PF_EO_", "event out_flags"),
    ("PF_Arbitrary_", "arbitrary data function"),
    ("PF_Callback_", "get_callback_addr"),
    ("PF_PlatData_", "get_platform_data"),
    ("PF_RenderOutputFlag_", "pre-render out flag"),
    ("PF_ChangeFlag_", "change flag"),
]:
    for name in constants(prefix):
        rows.append((group, prefix.rstrip("_"), "", name, "yes" if name in words else "no"))

CALLBACKS = {
    "PF_InteractCallbacks": "in_data->inter",
    "_PF_UtilCallbacks": "in_data->utils",
    "PF_ANSICallbacksBlock": "in_data->utils->ansi",
    "PF_ColorCallbacks": "in_data->utils->colorCB",
    "PF_PreRenderCallbacks": "PF_PreRenderExtra->cb",
    "PF_SmartRenderCallbacks": "PF_SmartRenderExtra->cb",
    "PF_EventCallbacks": "PF_EventExtra->cbs",
    "AEGP_ComputeCacheCallbacks": "AEGP Compute Cache",
}
STRUCTS = """PF_InData PF_OutData PF_LayerDef PF_ParamDef PF_SliderDef PF_FixedSliderDef PF_FloatSliderDef
PF_AngleDef PF_CheckBoxDef PF_ColorDef PF_PointDef PF_Point3DDef PF_PopupDef PF_ButtonDef PF_ArbitraryDef
PF_PathDef PF_CheckoutResult PF_PreRenderInput PF_PreRenderOutput PF_PreRenderExtra PF_RenderRequest
PF_SmartRenderInput PF_SmartRenderExtra PF_EventExtra PF_DoClickEventInfo PF_DrawEventInfo PF_KeyDownEvent
PF_AdjustCursorEventInfo PF_StylusEventInfo PF_PointerEventInfo PF_Context PF_EffectWindowInfo
PF_ItemWindowInfo PF_UserChangedParamExtra PF_ArbParamsExtra PF_GPUDeviceSetupInput PF_GPUDeviceSetupOutput
PF_GPUDeviceSetdownInput PF_GPUDeviceInfo PF_ExtDependenciesExtra PF_TranslateParamsToPrefsExtra
PF_SoundWorld PF_SoundFormatInfo PF_ChannelDesc PF_ChannelRef PF_ChannelChunk PF_MaskWorld PF_CompositeMode
PF_SampPB _PF_CustomUIInfo PF_PathVertex AEGP_LayerTransferMode AEGP_MaskFeather AEGP_KeyframeEase
AEGP_FootageInterp AEGP_SoundDataFormat""".split()
for struct, owner in CALLBACKS.items():
    for name in fields(struct):
        has = "no" if name in missing or name not in words else "yes"
        rows.append(("callback", owner, "", name, has))
for struct in STRUCTS:
    for name in fields(struct):
        rows.append(("field", struct.lstrip("_"), "", name, "yes" if name in words else "no"))
# The suites suite_table.rs has no functions of: their structs by name.
OTHERS = {
    ("PF AE Channel Suite", 1): "PF_ChannelSuite1",
    ("PF ANSI Suite", 1): "PF_ANSICallbacksSuite1",
    ("PF Color16 Suite", 1): "PF_ColorCallbacks16Suite1",
    ("PF Sampling8 Suite", 1): "PF_Sampling8Suite1",
    ("PF Sampling16 Suite", 1): "PF_Sampling16Suite1",
    ("PF Iterate8 Suite", 1): "PF_Iterate8Suite1",
    ("PF Iterate8 Suite", 2): "PF_Iterate8Suite2",
    ("PF iterate16 Suite", 1): "PF_iterate16Suite1",
    ("PF iterate16 Suite", 2): "PF_iterate16Suite2",
    ("PF iterateFloat Suite", 1): "PF_iterateFloatSuite1",
    ("PF iterateFloat Suite", 2): "PF_iterateFloatSuite2",
    ("AE Plugin Helper Suite2", 1): "PF_HelperSuite2",
    ("AEGP Mask Suite", 1): "PF_MaskSuite1",
    ("AEGP Sound Data Suite", 1): "AEGP_SoundDataSuite1",
    ("DRAWBOT Draw Suite", 1): "DRAWBOT_DrawbotSuite1",
    ("DRAWBOT Supplier Suite", 1): "DRAWBOT_SupplierSuite1",
    ("DRAWBOT Surface Suite", 1): "DRAWBOT_SurfaceSuite1",
    ("DRAWBOT Path Suite", 1): "DRAWBOT_PathSuite1",
    ("DRAWBOT Pen Suite", 1): "DRAWBOT_PenSuite1",
    ("DRAWBOT Image Suite", 1): "DRAWBOT_ImageSuite1",
}
given = set()
for line in suites.splitlines():
    if line.startswith("suite\t"):
        _, suite, version, function, has = line.split("\t")
        given.add((suite, int(version)))
        # A version the SDK's headers do not have.
        if (suite, int(version)) not in OTHERS:
            rows.append(("suite", suite, version, function, has))
for (suite, version), struct in OTHERS.items():
    for name in fields(struct):
        has = "no suite" if (suite, version) not in given else "no" if name in missing else "yes"
        rows.append(("suite", suite, str(version), name, has))

measured = []
for line in (here / "measured.tsv").read_text().splitlines():
    if line and not line.startswith("#"):
        group, owner, name, where = line.split("\t")
        measured.append((group, owner, name, where))
used = set()


def compared(group, owner, name):
    for m in measured:
        if m[0] == group and m[1] == owner and m[2] in ("*", name):
            used.add(m)
            return m[3]
    return ""


out = ["group\towner\tversion\tname\tin BAE\tcompared with AE 26.2.1"]
for group, owner, version, name, has in rows:
    where = compared(group, owner, name) if has == "yes" else ""
    out.append("\t".join([group, owner, version, name, has, where]))
stale = [m for m in measured if m not in used]
assert not stale, f"in measured.tsv, but not there: {stale}"
root = crate.parent.parent
names = dict.fromkeys("\t".join(line.split("\t")[:4]) for line in out)
(root / "docs" / "spec" / "aex-interface.tsv").write_text("\n".join(names) + "\n")
(root / "target").mkdir(exist_ok=True)
(root / "target" / "aex-interface-bae.tsv").write_text("\n".join(out) + "\n")
# The counts for docs/spec/aex-compat.md 3.16: of each suite its newest version only.
newest = {}
for group, owner, version, *_ in rows:
    if group == "suite" and version.isdigit():
        newest[owner] = max(newest.get(owner, 0), int(version))
count = collections.Counter()
for group, owner, version, name, has in rows:
    if group == "suite" and version != str(newest.get(owner)):
        continue
    kind = "suites (newest version)" if group == "suite" else group
    count[kind, "same" if has == "yes" and compared(group, owner, name) else has.split()[0]] += 1
    count["all", "same" if has == "yes" and compared(group, owner, name) else has.split()[0]] += 1
print(f"{len(rows)} rows, {len(newest)} suites")
print("| | same as AE | there, not compared | not there |")
print("|---|---|---|---|")
for kind in dict.fromkeys(k for k, _ in count):
    if kind != "all":
        print(f"| {kind} | {count[kind, 'same']} | {count[kind, 'yes']} | {count[kind, 'no']} |")
print(f"| all | {count['all', 'same']} | {count['all', 'yes']} | {count['all', 'no']} |")
