// Run with osascript -l JavaScript and After Effects' PID: the title of its window, which names the open project
// (with * when it has unsaved changes), and what each dialog on it says. Only reads, and asks for no permission:
// without Accessibility it says nothing.
ObjC.import("ApplicationServices");

function read(element, attribute) {
    const value = Ref();
    if ($.AXUIElementCopyAttributeValue(element, $(attribute), value) === 0) {
        return ObjC.unwrap(ObjC.castRefToObject(value[0]));
    }
}

function run([pid]) {
    if (!$.AXIsProcessTrusted()) return "";
    const app = $.AXUIElementCreateApplication(Number(pid));
    // AE in its modal loop can take more than a second to answer.
    $.AXUIElementSetMessagingTimeout(app, 5);
    const lines = [];
    for (const window of read(app, "AXWindows") || []) {
        const title = (read(window, "AXTitle") || "").trim();
        if (!read(window, "AXModal")) {
            if (/^Adobe After Effects/.test(title)) lines.push("open: " + title);
            continue;
        }
        const says = (read(window, "AXChildren") || [])
            .map(c => (read(c, "AXDescription") || read(c, "AXValue") || read(c, "AXTitle") || "").toString())
            .map(t => t.replace(/\s+/g, " ").trim())
            .filter(t => t && t !== title);
        lines.push("dialog: " + [title, ...says].filter(t => t).join(" | "));
    }
    return lines.join("\n");
}
