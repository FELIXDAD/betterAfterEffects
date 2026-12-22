// Run with osascript -l JavaScript and the PID being checked for a startup modal.
ObjC.import("ApplicationServices");

function read(element, attribute) {
    const value = Ref();
    if ($.AXUIElementCopyAttributeValue(element, $(attribute), value) === 0) {
        return ObjC.unwrap(ObjC.castRefToObject(value[0]));
    }
}

// The warning's title, how its message starts, a phrase it contains, the
// option that is already chosen and the button, per language AE runs in.
const LANGUAGES = [
    ["Warning", "Your disk cache folder", "enough available space", "Once Per Session", "OK"],
    ["警告", "磁盘缓存文件夹", "没有足够的可用空间", "每次会话", "确定"],
];

function run([pid]) {
    if (!$.AXIsProcessTrusted()) return "unavailable";

    const app = $.AXUIElementCreateApplication(Number(pid));
    // AE in its modal loop can take more than a second to answer.
    $.AXUIElementSetMessagingTimeout(app, 5);
    for (const window of read(app, "AXChildren") || []) {
        const text = LANGUAGES.find(([title]) => read(window, "AXTitle") === title);
        if (!text) continue;
        const [, start, phrase, session, accept] = text;

        const controls = read(window, "AXChildren") || [];
        const warning = controls.some(control => {
            const message = read(control, "AXDescription") || "";
            return message.startsWith(start) && message.includes(phrase);
        });
        if (!warning) continue;

        const once = controls.find(control => read(control, "AXRole") === "AXRadioButton" &&
            read(control, "AXDescription") === session);
        const ok = controls.find(control => read(control, "AXRole") === "AXButton" &&
            read(control, "AXDescription") === accept);
        if (!once || !read(once, "AXValue") || !ok) return "blocked";
        return $.AXUIElementPerformAction(ok, $("AXPress")) === 0 ? "dismissed" : "blocked";
    }
    return "absent";
}
