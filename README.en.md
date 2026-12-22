<div align="center">

<img src="assets/icons/app/bae.svg" width="88" alt="BAE icon">

# BAE

**A free, open-source alternative to After Effects. Runs on Mac and Windows and opens your .aep projects directly.**

Better After Effects · [中文](README.md)

</div>

![The BAE workspace: Project panel, Composition viewer, Timeline and Version History](docs/images/bae-main.webp)

<div align="center">

<table>
<tr>
<td align="center"><a href="https://github.com/FELIXDAD/betterAfterEffects/releases/latest"><b>Download for Mac</b></a><br><sub>Apple silicon · macOS 12 or later</sub></td>
<td align="center"><a href="https://github.com/FELIXDAD/betterAfterEffects/releases/latest"><b>Download for Windows</b></a><br><sub>Windows 10 / 11 · 64-bit</sub></td>
</tr>
</table>

<sub>This is a development release (0.2.0) and it has bugs. <a href="docs/releases/0.2.0.md">0.2.0 release notes</a> · <a href="CHANGELOG.md">Changelog</a> (both in Chinese)</sub>

</div>

**First launch on a Mac**: the app is not notarized by Apple, so macOS asks you to allow it once.

1. Open the `.dmg`, drag BAE into Applications and open it. When macOS says it cannot verify the app, close the message.
2. Open System Settings → Privacy & Security, scroll to the message about BAE and click Open Anyway.
3. Confirm with Open. From then on BAE opens normally.

On Windows, if you see "Windows protected your PC", click More info, then Run anyway.

<p align="center">
<img src="docs/images/bae-graph-editor.webp" width="560" alt="Dragging a keyframe's Bezier handle in the Graph Editor while the picture in the viewer follows">
<br>
<sub>Graph Editor: drag a keyframe's handle and the picture follows live.</sub>
</p>

## What it does

- **Opens .aep and saves back to .aep.** Shapes, text, masks, effects and expressions come in; a timestamped backup is kept before the original is overwritten.
- **Uses your AE plug-ins and scripts.** Third-party effect plug-ins in the AE plug-ins folder show up in the Effect menu, each in its own process, so a crashing plug-in does not take BAE down. `.jsx` scripts, ScriptUI panels and CEP extension panels run too.
- **Runs on the GPU.** Preview, parameter drags and export run on Metal (Mac) or Direct3D 12 (Windows); changing one layer only redraws what it affects.
- **Lets several people edit one project.** Put the project in a shared folder (a NAS, for example) and open it: you see where others are working and where their pointers are, with version history, branches and an activity log.
- **Lets AI assistants work in it.** A running BAE has an MCP endpoint, so assistants such as Claude can create comps, add layers and effects and set keyframes in the open project. Every step is in the activity log and can be undone.
- **Comes in several skins.** Besides the AE look there are BAE, VS Code, Codex, Claude Code, One Dark, Dracula, Nord and GitHub styles, and you can make your own.

<!-- Speed comparison with AE: add the numbers here once the official benchmark is out. -->

## Not there yet

- Saving `.aep` has only been checked with AE 26.2.1 on the Mac. Some content (mesh warp, pseudo effects, Essential Graphics and a few more) cannot be written to `.aep` yet; BAE lists it before saving.
- Third-party plug-ins are being checked one by one; a few do not work on Windows yet.
- Windows cannot decode H.264 4:2:2 10-bit footage yet.
- Eight blend modes inside shape layers are drawn as Normal for now, with a warning.

## Reporting a problem

[Open an issue](https://github.com/FELIXDAD/betterAfterEffects/issues/new) with your OS and BAE version (About BAE), the steps, a screenshot or recording, the log (Mac: `~/Library/Logs/BAE/`, Windows: `%LOCALAPPDATA%\BAE\Logs\`, crash reports in `Crashes`), and if you can, the project or a small one that shows the problem.

## For developers

[Building and running](docs/BUILDING.md) · [Vision](docs/VISION.md) · [Architecture](docs/ARCHITECTURE.md) · [Workstreams](docs/WORKSTREAMS.md) · [Rules for agents](AGENTS.md) (in Chinese)

## License

[Apache License 2.0](LICENSE).

After Effects is a trademark of Adobe. BAE is an independent open-source project, not affiliated with or endorsed by Adobe.
