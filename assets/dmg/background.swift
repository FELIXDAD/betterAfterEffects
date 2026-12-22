// Draws the disk image's window background, assets/dmg/background.tiff: the
// same picture at 1x and 2x in one file, so that Finder shows the sharp one on
// a Retina display. Run on a Mac after changing it:
//
//   swift assets/dmg/background.swift assets/dmg/background.tiff
//
// Finder writes the icons' names itself, black in the light appearance and
// white in the dark one or the other way round, and a window has one
// background for both. The color behind the names therefore has a luminance of
// about 0.18, where black and white text have the same contrast, 4.6:1.
//
// The positions match xtask/src/dmg.rs.

import AppKit

let size = NSSize(width: 660, height: 480)
let iconY: CGFloat = 168
let appX: CGFloat = 180
let folderX: CGFloat = 480

func rgb(_ r: Int, _ g: Int, _ b: Int) -> NSColor {
    NSColor(srgbRed: CGFloat(r) / 255, green: CGFloat(g) / 255, blue: CGFloat(b) / 255, alpha: 1)
}

/// `text` centered on x = `x` with its first line's top at `y`; returns its bottom.
@discardableResult
func write(_ text: String, x: CGFloat, y: CGFloat, width: CGFloat, size: CGFloat,
           weight: NSFont.Weight, color: NSColor, spacing: CGFloat = 0) -> CGFloat {
    let style = NSMutableParagraphStyle()
    style.alignment = .center
    style.lineSpacing = spacing
    // Breaks Chinese between characters but keeps "Apple" and the marks whole.
    style.lineBreakStrategy = [.standard]
    let string = NSAttributedString(string: text, attributes: [
        .font: NSFont.systemFont(ofSize: size, weight: weight),
        .foregroundColor: color,
        .paragraphStyle: style,
    ])
    let bounds = string.boundingRect(with: NSSize(width: width, height: 400),
                                     options: [.usesLineFragmentOrigin, .usesFontLeading])
    let rect = NSRect(x: x - width / 2, y: y, width: width, height: ceil(bounds.height))
    string.draw(with: rect, options: [.usesLineFragmentOrigin, .usesFontLeading])
    return rect.maxY
}

func draw() {
    let all = NSRect(origin: .zero, size: size)
    // A slate blue of the app icon's family, as light as the names need.
    rgb(0x6f, 0x76, 0x86).setFill()
    all.fill()

    // What to do, above the icons.
    let white = NSColor.white
    write("将 BAE 拖到“应用程序”文件夹", x: size.width / 2, y: 22, width: 560, size: 19,
          weight: .semibold, color: white)
    write("Drag BAE into the Applications folder", x: size.width / 2, y: 50, width: 560, size: 13,
          weight: .regular, color: white)

    // The arrow from the app to the folder.
    let arrow = NSBezierPath()
    arrow.lineWidth = 7
    arrow.lineCapStyle = .round
    arrow.lineJoinStyle = .round
    let middle = (appX + folderX) / 2
    arrow.move(to: NSPoint(x: middle - 36, y: iconY))
    arrow.line(to: NSPoint(x: middle + 36, y: iconY))
    arrow.move(to: NSPoint(x: middle + 14, y: iconY - 22))
    arrow.line(to: NSPoint(x: middle + 36, y: iconY))
    arrow.line(to: NSPoint(x: middle + 14, y: iconY + 22))
    white.setStroke()
    arrow.stroke()

    // The note about the first launch, on a dark strip along the bottom.
    let strip = NSRect(x: 0, y: 290, width: size.width, height: size.height - 290)
    rgb(0x1b, 0x1f, 0x2e).setFill()
    strip.fill()
    let bottom = write(
        "安装包采用本地签名，未经 Apple 公证。\n首次打开若被拦截，可到「系统设置 → 隐私与安全性」选择「仍要打开」。",
        x: size.width / 2, y: strip.minY + 20, width: 580, size: 13, weight: .medium,
        color: white, spacing: 4)
    write(
        "This build is signed locally and not notarized by Apple.\nIf macOS blocks it the first time, open System Settings → Privacy & Security and choose Open Anyway.",
        x: size.width / 2, y: bottom + 12, width: 600, size: 12, weight: .regular,
        color: rgb(0xc3, 0xc8, 0xd4), spacing: 3)
}

func render(scale: Int) -> NSBitmapImageRep {
    let rep = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: Int(size.width) * scale, pixelsHigh: Int(size.height) * scale,
        bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
        colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    let srgb = rep.retagging(with: .sRGB)!
    srgb.size = size
    let context = NSGraphicsContext(bitmapImageRep: srgb)!
    let cg = context.cgContext
    // Top-left origin, like the window's coordinates.
    cg.translateBy(x: 0, y: size.height)
    cg.scaleBy(x: 1, y: -1)
    NSGraphicsContext.current = NSGraphicsContext(cgContext: cg, flipped: true)
    draw()
    NSGraphicsContext.current = nil
    return srgb
}

let reps = [render(scale: 1), render(scale: 2)]
let output = CommandLine.arguments.count > 1 ? CommandLine.arguments[1] : "background.tiff"
let tiff = NSBitmapImageRep.tiffRepresentationOfImageReps(in: reps, using: .lzw, factor: 0)!
try tiff.write(to: URL(fileURLWithPath: output))
if CommandLine.arguments.count > 2 {
    // A PNG of the 2x picture, to look at.
    try reps[1].representation(using: .png, properties: [:])!
        .write(to: URL(fileURLWithPath: CommandLine.arguments[2]))
}
print("\(output): \(tiff.count) bytes")
