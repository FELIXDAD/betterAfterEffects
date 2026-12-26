# The menu bar of a running Premiere: what is in it, with the number of each command. Only reads: the
# menus are told that they are about to be shown, so that they are filled, but none is opened.
param([int]$ProcessId, [string]$To)
if (-not ('BaeMenus' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class BaeMenus {
    delegate bool Each(IntPtr window, IntPtr more);
    [DllImport("user32.dll")] static extern bool EnumWindows(Each each, IntPtr more);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    [DllImport("user32.dll")] static extern IntPtr GetMenu(IntPtr window);
    [DllImport("user32.dll")] static extern int GetMenuItemCount(IntPtr menu);
    [DllImport("user32.dll")] static extern IntPtr GetSubMenu(IntPtr menu, int at);
    [DllImport("user32.dll")] static extern uint GetMenuItemID(IntPtr menu, int at);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetMenuString(IntPtr menu, uint at, StringBuilder text, int most, uint flags);
    [DllImport("user32.dll")] static extern uint GetMenuState(IntPtr menu, uint at, uint flags);
    [DllImport("user32.dll")] static extern IntPtr SendMessageTimeout(IntPtr window, uint message, IntPtr a, IntPtr b, uint flags, uint wait, out IntPtr result);
    static void Read(IntPtr window, IntPtr menu, int depth, StringBuilder all) {
        int n = GetMenuItemCount(menu);
        for (int i = 0; i < n && depth < 6; i++) {
            var text = new StringBuilder(400); GetMenuString(menu, (uint)i, text, 400, 0x400);
            uint state = GetMenuState(menu, (uint)i, 0x400);
            IntPtr sub = GetSubMenu(menu, i);
            // (Of a submenu that is how many it has.)
            if (sub == IntPtr.Zero && (state & 0x800) != 0) { all.Append(new string('\t', depth) + "-\n"); continue; }
            all.Append(new string('\t', depth) + (sub == IntPtr.Zero ? GetMenuItemID(menu, i).ToString() : ">") + "|" + text.ToString().Replace("\t", "|") + "\n");
            if (sub != IntPtr.Zero) {
                IntPtr result; SendMessageTimeout(window, 0x117, sub, new IntPtr(i), 2, 2000, out result);
                Read(window, sub, depth + 1, all);
            }
        }
    }
    public static string Of(int process) {
        var all = new StringBuilder();
        EnumWindows(delegate(IntPtr window, IntPtr more) {
            uint owner; GetWindowThreadProcessId(window, out owner);
            if (owner == (uint)process) {
                IntPtr menu = GetMenu(window);
                if (menu != IntPtr.Zero && GetMenuItemCount(menu) > 3 && all.Length == 0) Read(window, menu, 0, all);
            }
            return true;
        }, IntPtr.Zero);
        return all.ToString();
    }
}
'@
}
$text = [BaeMenus]::Of($ProcessId)
[IO.File]::WriteAllText($To, $(if ($text) { $text } else { 'no menu bar of Windows' }), (New-Object System.Text.UTF8Encoding($false)))
