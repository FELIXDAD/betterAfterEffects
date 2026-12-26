<h1 align="center">
  <img src="assets/icons/app/bae.svg" alt="" width="56" valign="middle"> BAE
</h1>

<p align="center">
  <!-- Add the star and download badges back once the numbers are worth showing. -->
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-3B6BFF?style=flat&labelColor=24292f" alt="License: Apache-2.0"></a>
  <img src="https://img.shields.io/badge/macOS%20%7C%20Windows-3B6BFF?style=flat" alt="Runs on macOS and Windows">
  <a href="https://www.bilibili.com/video/BV1cbSGz1EgS"><img src="https://img.shields.io/badge/Bilibili-watch%20the%20video-3B6BFF?style=flat&labelColor=24292f&logo=bilibili&logoColor=white" alt="The introduction video on Bilibili (in Chinese)"></a>
  <a href="https://rimlight.studio/"><img src="https://img.shields.io/badge/Website-rimlight.studio-3B6BFF?style=flat&labelColor=24292f&logo=data:image/svg%2bxml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCIgZmlsbD0ibm9uZSIgc3Ryb2tlPSJ3aGl0ZSIgc3Ryb2tlLXdpZHRoPSIyIj48Y2lyY2xlIGN4PSIxMiIgY3k9IjEyIiByPSIxMCIvPjxwYXRoIGQ9Ik0yIDEyaDIwTTEyIDJjMyAzIDQgNi41IDQgMTBzLTEgNy00IDEwYy0zLTMtNC02LjUtNC0xMHMxLTcgNC0xMHoiLz48L3N2Zz4%3D&logoColor=white" alt="The author's website, rimlight.studio"></a>
</p>

<p align="center"><sub><a href="README.md">中文</a> · English</sub></p>

<h2 align="center">A free, open-source After Effects alternative.</h2>

<p align="center">
  Open your .aep directly and keep your AE plug-ins and scripts.<br>
  Several people can edit one project, and AI can lend a hand.
</p>

<!-- Point "See how it works" at the film once it is out. -->
<h3 align="center"><a href="https://github.com/FELIXDAD/betterAfterEffects/releases/tag/v0.2.5"><ins>Download BAE</ins></a> &nbsp;·&nbsp; <a href="#what-it-does"><ins>See how it works →</ins></a> &nbsp;·&nbsp; <a href="https://github.com/FELIXDAD/bae-promo-film"><ins>Promo film project</ins></a></h3>

<p align="center">
  <img src="docs/images/bae-hero.jpg" alt="BAE with the blue motion project: composition, timeline and Properties panel; bottom right, the real record of Claude's MCP calls that built this project" width="960">
</p>

## Eleven times After Effects' score

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/score-en-dark.svg">
  <img src="docs/images/score-en-light.svg" alt="Overall score: BAE 0.2.4 302,976, After Effects 26.2.1 28,090. 2D: 3,408 against 409; 3D: 4,172 against 404; tracking: 1,956 against 134" width="960">
</picture>

<sub>Calculated with PugetBench's published formula, on scenes of our own, on the same Mac mini M6; higher is better. [Every test and how it is calculated](docs/performance.md#跑分) (in Chinese)</sub>

## Renders 4 to 14 times as fast

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/speed-en-dark.svg">
  <img src="docs/images/speed-en-light.svg" alt="Seconds BAE and After Effects take to render the same project, eight scenes: shapes and text 0.48 against 6.9, blur and drop shadow 0.51 against 6.4, pre-comps four deep 0.73 against 8.2, 3D layers with lights 0.99 against 10.2, color correction 0.77 against 6.1, blending modes 2.4 against 16.2, blurred track mattes 1.1 against 7.1, Sapphire S_Glow 2.0 against 8.8" width="960">
</picture>

The same project on the same Mac mini M6, from starting the program to the last frame written, the median of three rounds; the pictures differ from AE's by 0.44 of 255 levels on average at most. BAE 0.2.4, measured on 2026-12-25. Other computers give other numbers.

<img src="docs/images/export-en.webp" alt="Screen recordings of both programs exporting the same project, 60 times as fast: BAE 0.2.4 takes 1:13, After Effects 26.2.1 takes 20:30" width="960">

Adobe's multi-frame rendering benchmark project, enlarged to 4K at 60 fps, 1,033 frames, exported from both programs' own windows. BAE is version 0.2.4. [How it was recorded](docs/performance.md#导出-adobe-的基准工程) (in Chinese)

Preview playback, the numbers on Windows, what became slower since the last version and what was not compared: [performance](docs/performance.md) (in Chinese). The script and the scenes are public: [measure it yourself](tools/ae-compare/README.md).

## What it does

<table>
<tr>
<td width="50%" valign="middle">

### Open .aep, save .aep

Open your AE project in BAE with its layers, keyframes, expressions, masks and effects. Save back to .aep; a backup is kept before the original is overwritten.

[Docs →](docs/user/ae-interop.md)

</td>
<td width="50%">
<picture><source srcset="docs/images/feat-aep.webp" type="image/webp"><img src="docs/images/feat-aep.jpg" alt="An .aep made in AE opens in BAE; the title keyframes, a dot expression, the panel mask and the background effect are revealed one by one" width="100%"></picture>
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### Your AE plug-ins and scripts

Third-party effect plug-ins in the AE plug-ins folder just work, and so do .jsx scripts, ScriptUI and CEP extension panels. Here a script colours 30 layers.

[Docs →](docs/user/ae-plugins.md)

</td>
<td width="50%">
<picture><source srcset="docs/images/feat-script.webp" type="image/webp"><img src="docs/images/feat-script.jpg" alt="After rainbow-labels.jsx runs, the layer bars change from one colour to a different colour per layer and the script reports what it did" width="100%"></picture>
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### Graph Editor

Drag a keyframe's Bezier handle and the curve and the picture follow live.

[Docs →](docs/ui/motion-parity.md)

</td>
<td width="50%">
<picture><source srcset="docs/images/feat-graph.webp" type="image/webp"><img src="docs/images/feat-graph.jpg" alt="Dragging a keyframe's Bezier handle in the Graph Editor while the curve and the viewer follow" width="100%"></picture>
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### 3D models

Use glTF, GLB, OBJ and FBX files as layers. They share one composition with text and lights, in front of or behind each other.

[Docs →](docs/releases/0.2.0.md#3d跟踪与视觉工具)

</td>
<td width="50%">
<picture><source srcset="docs/images/feat-model.webp" type="image/webp"><img src="docs/images/feat-model.jpg" alt="A marble bust turns in front of the big letters BAE while a line of text passes in front of it and turns black where it crosses the bust" width="100%"></picture>
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### Edit together

Put the project in a shared folder (a NAS, for example) and open it: you see which layer others are changing and where their pointers are.

[Docs →](docs/user/collab.md)

</td>
<td width="50%">
<picture><source srcset="docs/images/feat-collab.webp" type="image/webp"><img src="docs/images/feat-collab.jpg" alt="In the viewer, the text someone else is editing carries their name" width="100%"></picture>
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### Let AI do the work

BAE has an MCP endpoint. The clip shows Claude's MCP calls building this blue animation from an empty project, at 4× speed; every step can be seen and undone.

[Docs →](docs/agent-guide/connect-claude-code.md)

</td>
<td width="50%">
<picture><source srcset="docs/images/feat-agent.webp" type="image/webp"><img src="docs/images/feat-agent.jpg" alt="Claude adds tiles to the composition over MCP; a claude-code tag shows the step it is doing" width="100%"></picture>
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### Versions and branches

Save named versions and restore one with a click; start a branch to try another direction without touching the main line.

[Docs →](docs/user/collab.md#版本和分支)

</td>
<td width="50%">
<picture><source srcset="docs/images/feat-history.webp" type="image/webp"><img src="docs/images/feat-history.jpg" alt="Restoring the version "初稿：宝蓝" turns the background from purple back to royal blue" width="100%"></picture>
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### Pack only what is used

Collect the project and its footage into one .baez; with trimming on, long clips keep only the seconds used. A 344 MB video using 4 seconds packed to 23 MB.

[Docs →](docs/user/project-files.md)

</td>
<td width="50%">
<picture><source srcset="docs/images/feat-pack.webp" type="image/webp"><img src="docs/images/feat-pack.jpg" alt="The Pack Project dialog with trimming turned on, saving one .baez" width="100%"></picture>
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### Skins

Besides the AE look there are BAE, VS Code, Codex, Claude Code, Dracula and Nord style skins, and you can tune the colours.

[Docs →](docs/ui/skins.md)

</td>
<td width="50%">
<picture><source srcset="docs/images/feat-skins.webp" type="image/webp"><img src="docs/images/feat-skins.jpg" alt="The same corner of the window in the BAE, VS Code dark and light, Claude Code, Dracula and Nord skins" width="100%"></picture>
</td>
</tr>
</table>

### And also

- **AE animation presets**: with AE installed, its 621 `.ffx` presets are listed automatically; double-click to apply one.
- **Expressions**: common code is compiled, so projects full of expressions stay fast; error messages match AE.
- **3D**: 3D model layers with materials and textures, shadows, extruded and bevelled text and shapes, environment lighting.
- **Tracking and roto**: 3D Camera Tracker, Warp Stabilizer, Roto Brush and Refine Edge, Content-Aware Fill, Puppet pins.
- **Text**: vertical text, per-character 3D, text animators and selectors; newly installed fonts work right away.
- **Render Queue**: AE 26's layout, H.264, HEVC and image sequences; `bae render` on the command line for batches.
- **MCP tools**: assistants can read the project, create comps and layers, add effects, set keyframes, save versions and undo.
- **A complete example**: the project of the promo film is public at [bae-promo-film](https://github.com/FELIXDAD/bae-promo-film): 2:41, 4K 60 fps, animated by Claude inside BAE. Open it and look at every keyframe.
- **Chinese and English UI**: AE's official Chinese terms; switch languages without restarting.

## What it opens

- Projects　`.aep` `.bae` `.baez`, and Motion Graphics templates made in AE (`.mogrt`)
- Scripts and extensions　`.jsx` `.jsxbin`　CEP panels
- Plug-ins　`.aex` (Windows)　`.plugin` (Mac)
- Video　`.mov` `.mp4` `.m4v` (ProRes, H.264, HEVC, QuickTime Animation); with the optional decoder component also AV1, VP9, CineForm, DNxHD, MXF, WMV and GIF
- Images　`.png` `.jpg` `.tif` `.exr` `.dpx` `.psd` `.psb` `.webp`
- Vector　`.ai` `.pdf`
- 3D models　`.gltf` `.glb` `.obj` `.fbx`
- Audio　`.wav` `.aif` `.mp3` `.m4a` `.aac` `.flac`
- Data　`.json` `.csv`

Export: MP4 and MOV (H.264, HEVC, plus ProRes on the Mac), PNG / JPEG / TIFF / EXR sequences, WAV, and AE scripts (`.jsx`) and Lottie (`.json`).

## Install

Download the file for your system from the [0.2.5 release page](https://github.com/FELIXDAD/betterAfterEffects/releases/tag/v0.2.5).

- **Mac**: `aarch64-macos.dmg`, Apple silicon, macOS 12 or later. Drag BAE into Applications.
- **Windows**: `x86_64-windows.zip`, Windows 10 / 11, 64-bit. Unzip everything and run `bae.exe`.

<details>
<summary>Mac blocks the first launch? Read this</summary>

The app is not notarized by Apple, so allow it once:

1. Open BAE. When macOS says it cannot verify the app, close the message.
2. Open System Settings → Privacy & Security, scroll to the message about BAE and click Open Anyway.
3. Confirm with Open. From then on BAE opens normally.

On Windows, if you see "Windows protected your PC", click More info, then Run anyway.

</details>

## Not there yet

- Saving `.aep` has only been checked with AE 2026: 159 real projects written again by BAE all open in it. Only a few things cannot be written yet: the effects Numbers, Apply Color LUT and Object Matte when they were added in BAE, OCIO colour spaces, film and log colour profiles, and `.spi1d` and `.spi3d` LUTs. BAE lists them before it saves.
- Cineware and mocha shape are not supported; other third-party plug-ins are being checked one by one.
- Some CC effects match AE only when AE is installed, because BAE then renders them with AE's own plug-ins. Without AE, BAE's own versions look noticeably different.
- `wiggle()` and `random()` move by the same amount and at the same pace as in AE, but the exact value on a given frame differs.
- Floating panels on Windows are still drawn inside the main window.
- No Intel Mac or Linux builds yet.

## Reporting a problem

[Open an issue](https://github.com/FELIXDAD/betterAfterEffects/issues/new) with your OS and BAE version (About BAE), the steps, a screenshot or recording, the log (Mac: `~/Library/Logs/BAE/`, Windows: `%LOCALAPPDATA%\BAE\Logs\`), and if you can, a small project that shows the problem.

## For developers

[Building and running](docs/BUILDING.md) · [Vision](docs/VISION.md) · [Architecture](docs/ARCHITECTURE.md) · [Workstreams](docs/WORKSTREAMS.md) · [Rules for agents](AGENTS.md) (in Chinese)

## License

[Apache License 2.0](LICENSE). After Effects is a trademark of Adobe. BAE is an independent open-source project, not affiliated with or endorsed by Adobe.
