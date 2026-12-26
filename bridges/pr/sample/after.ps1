# When Premiere is closed again: the numbers in the frames and how loud the sound is, as text. The
# pictures and the sound are not needed any more then.
param([string]$Results)
Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @'
using System;
using System.Drawing;
using System.IO;
using System.Text;
public static class BaeRead {
    // Ten bars, the lowest bit left. -1: something else, -2: nothing (see-through or black where a bar is).
    public static string Number(string file) {
        using (var b = new Bitmap(file)) {
            int n = 0; bool odd = false; var raw = new StringBuilder();
            for (int i = 0; i < 10; i++) {
                Color c = b.GetPixel((16 + 32 * i) * b.Width / 320, b.Height / 2); int v = c.A * (c.R + c.G + c.B) / 765;
                raw.Append(v).Append(i < 9 ? "," : ""); if (v > 160) n |= 1 << i; else if (v > 70) odd = true;
            }
            return (odd ? "?" : n.ToString()) + " " + raw;
        }
    }
    public static string Loud(string file) {
        var b = File.ReadAllBytes(file); int p = 12, ch = 2, rate = 48000, bits = 16, data = 0, len = 0;
        while (p + 8 <= b.Length) { string id = Encoding.ASCII.GetString(b, p, 4); int n = BitConverter.ToInt32(b, p + 4);
            if (id == "fmt ") { ch = BitConverter.ToInt16(b, p + 10); rate = BitConverter.ToInt32(b, p + 12); bits = BitConverter.ToInt16(b, p + 22); }
            if (id == "data") { data = p + 8; len = Math.Min(n, b.Length - data); break; } p += 8 + n + (n & 1); }
        int step = ch * bits / 8, w = rate / 50; var all = new StringBuilder(rate + " " + bits + "\n");
        for (int at = 0; (at + w) * step <= len; at += rate / 10) { double e = 0;
            for (int i = 0; i < w; i++) { double v = BitConverter.ToInt16(b, data + (at + i) * step) / 32768.0; e += v * v; }
            all.AppendFormat(System.Globalization.CultureInfo.InvariantCulture, "{0:0.0}:{1:0.00000} ", at / (double)rate, Math.Sqrt(2 * e / w)); }
        return all.ToString();
    }
}
'@
$plain = New-Object System.Text.UTF8Encoding($false)
$frames = Join-Path $Results 'frames'
$lines = foreach ($f in Get-ChildItem $frames -Filter *.png -ErrorAction SilentlyContinue | Sort-Object Name) { "$($f.BaseName) $([BaeRead]::Number($f.FullName))" }
[IO.File]::WriteAllLines((Join-Path $Results 'numbers.txt'), [string[]]@($lines), $plain)
foreach ($f in Get-ChildItem $Results -Filter *.wav) { [IO.File]::WriteAllText((Join-Path $Results ($f.BaseName + '.loud.txt')), [BaeRead]::Loud($f.FullName), $plain); Remove-Item $f.FullName }
if (@($lines).Count) { Get-ChildItem $frames -Filter R*.png | Remove-Item }
