param([ValidateSet('set','read','probe')][string]$Mode, [string]$Path, [int]$Count = 1000)
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new()
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
Add-Type -ReferencedAssemblies System.dll,System.Windows.Forms.dll -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
public class ClipboardStatus {
    [DllImport("user32.dll", SetLastError=true)] public static extern bool OpenClipboard(IntPtr window);
    [DllImport("user32.dll")] public static extern bool CloseClipboard();
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern uint RegisterClipboardFormat(string name);
    [DllImport("user32.dll", SetLastError=true)] static extern bool EmptyClipboard();
    [DllImport("user32.dll", SetLastError=true)] static extern IntPtr SetClipboardData(uint format, IntPtr memory);
    [DllImport("kernel32.dll")] static extern IntPtr GlobalAlloc(uint flags, UIntPtr size);
    [DllImport("kernel32.dll")] static extern IntPtr GlobalLock(IntPtr memory);
    [DllImport("kernel32.dll")] static extern bool GlobalUnlock(IntPtr memory);
    [DllImport("kernel32.dll")] static extern IntPtr GlobalFree(IntPtr memory);
    [DllImport("user32.dll")] static extern IntPtr GetClipboardData(uint format);
    [DllImport("kernel32.dll")] static extern UIntPtr GlobalSize(IntPtr memory);
    [DllImport("ole32.dll")] static extern int OleGetClipboard(out System.Runtime.InteropServices.ComTypes.IDataObject data);
    [DllImport("ole32.dll")] static extern void ReleaseStgMedium(ref System.Runtime.InteropServices.ComTypes.STGMEDIUM medium);
    public static string ReadHtml(System.Windows.Forms.IDataObject data, out int retries) {
        retries = 0;
        for (int attempt = 0; attempt < 10; attempt++) {
            if (data != null && !data.GetDataPresent(System.Windows.Forms.DataFormats.Html)) return null;
            var html = data == null ? null : data.GetData(System.Windows.Forms.DataFormats.Html) as string;
            if (!String.IsNullOrEmpty(html)) return html;
            if (attempt == 9) return html;
            retries++;
            System.Threading.Thread.Sleep(10);
            data = System.Windows.Forms.Clipboard.GetDataObject();
        }
        return null;
    }
    public static object ProbeHtml(int count, string expected, string ready) {
        var format = RegisterClipboardFormat("HTML Format");
        int successful = 0;
        int recovered = 0;
        System.IO.File.WriteAllText(ready, "ready");
        for (int index = 0; index < count; index++) {
            var data = System.Windows.Forms.Clipboard.GetDataObject();
            int retries;
            var html = ReadHtml(data, out retries);
            if (retries != 0) recovered++;
            if (html != null && html.Contains(expected)) {
                successful++;
                System.Threading.Thread.Sleep(1);
                continue;
            }
            var native = Read(format);
            System.Runtime.InteropServices.ComTypes.IDataObject ole;
            Marshal.ThrowExceptionForHR(OleGetClipboard(out ole));
            var descriptor = new System.Runtime.InteropServices.ComTypes.FORMATETC {
                cfFormat = unchecked((short)format),
                dwAspect = System.Runtime.InteropServices.ComTypes.DVASPECT.DVASPECT_CONTENT,
                lindex = -1,
                tymed = System.Runtime.InteropServices.ComTypes.TYMED.TYMED_HGLOBAL
            };
            var medium = new System.Runtime.InteropServices.ComTypes.STGMEDIUM();
            byte[] copy;
            try {
                ole.GetData(ref descriptor, out medium);
                int size = checked((int)GlobalSize(medium.unionmember).ToUInt64());
                copy = new byte[size];
                var pointer = GlobalLock(medium.unionmember);
                try { if (size != 0) Marshal.Copy(pointer, copy, 0, size); }
                finally { GlobalUnlock(medium.unionmember); }
            } finally {
                ReleaseStgMedium(ref medium);
                Marshal.ReleaseComObject(ole);
            }
            return new {
                successful, recovered, index, html,
                nativeSize = native.Length, nativeBytes = Convert.ToBase64String(native),
                oleSize = copy.Length, oleBytes = Convert.ToBase64String(copy)
            };
        }
        return new { successful, recovered };
    }
    public static byte[] Read(uint format) {
        bool opened = false;
        try {
            for (int attempt = 0; attempt < 30; attempt++) {
                if (OpenClipboard(IntPtr.Zero)) { opened = true; break; }
                System.Threading.Thread.Sleep(100);
            }
            if (!opened) throw new Win32Exception(Marshal.GetLastWin32Error());
            var handle = GetClipboardData(format);
            if (handle == IntPtr.Zero) throw new Win32Exception(Marshal.GetLastWin32Error());
            ulong size = GlobalSize(handle).ToUInt64();
            if (size > 4 * 1024 * 1024) throw new InvalidOperationException("Clipboard diagnostic too large");
            var pointer = GlobalLock(handle);
            if (pointer == IntPtr.Zero) throw new Win32Exception(Marshal.GetLastWin32Error());
            try {
                var bytes = new byte[(int)size];
                Marshal.Copy(pointer, bytes, 0, bytes.Length);
                return bytes;
            } finally { GlobalUnlock(handle); }
        } finally { if (opened) CloseClipboard(); }
    }
    public static void Write(IntPtr owner, uint[] formats, byte[][] values) {
        var buffers = new IntPtr[values.Length];
        bool opened = false;
        try {
            for (int index = 0; index < values.Length; index++) {
                buffers[index] = GlobalAlloc(2, new UIntPtr((uint)values[index].Length));
                if (buffers[index] == IntPtr.Zero) throw new InvalidOperationException("Cannot allocate clipboard fixture");
                var pointer = GlobalLock(buffers[index]);
                if (pointer == IntPtr.Zero) throw new InvalidOperationException("Cannot lock clipboard fixture");
                Marshal.Copy(values[index], 0, pointer, values[index].Length);
                GlobalUnlock(buffers[index]);
            }
            for (int attempt = 0; attempt < 30; attempt++) {
                if (OpenClipboard(owner)) { opened = true; break; }
                System.Threading.Thread.Sleep(100);
            }
            if (!opened || !EmptyClipboard()) throw new Win32Exception(Marshal.GetLastWin32Error());
            for (int index = 0; index < buffers.Length; index++) {
                if (SetClipboardData(formats[index], buffers[index]) == IntPtr.Zero)
                    throw new Win32Exception(Marshal.GetLastWin32Error());
                buffers[index] = IntPtr.Zero;
            }
        } finally {
            if (opened) CloseClipboard();
            foreach (var buffer in buffers) if (buffer != IntPtr.Zero) GlobalFree(buffer);
        }
    }
}
'@
if ($Mode -eq 'probe') {
    $value = Get-Content -LiteralPath $Path -Raw -Encoding UTF8 | ConvertFrom-Json
    [ClipboardStatus]::ProbeHtml($Count, $value.html, $value.ready) | ConvertTo-Json -Compress -Depth 8
} elseif ($Mode -eq 'set') {
    $value = Get-Content -LiteralPath $Path -Raw -Encoding UTF8 | ConvertFrom-Json
    $formats = [System.Collections.Generic.List[uint32]]::new()
    $values = [System.Collections.Generic.List[byte[]]]::new()
    if ($null -ne $value.text) {
        $formats.Add(13)
        $values.Add([System.Text.Encoding]::Unicode.GetBytes($value.text + [char]0))
    }
    if ($null -ne $value.html) {
        $header = "Version:0.9`r`nStartHTML:{0:D10}`r`nEndHTML:{1:D10}`r`nStartFragment:{2:D10}`r`nEndFragment:{3:D10}`r`n"
        $prefix = '<html><body><!--StartFragment-->'
        $body = $prefix + $value.html + '<!--EndFragment--></body></html>'
        $start = [System.Text.Encoding]::UTF8.GetByteCount(($header -f 0, 0, 0, 0))
        $fragment = $start + [System.Text.Encoding]::UTF8.GetByteCount($prefix)
        $formatted = $header -f $start, ($start + [System.Text.Encoding]::UTF8.GetByteCount($body)), $fragment, ($fragment + [System.Text.Encoding]::UTF8.GetByteCount($value.html))
        $formats.Add([ClipboardStatus]::RegisterClipboardFormat('HTML Format'))
        $values.Add([System.Text.Encoding]::UTF8.GetBytes($formatted + $body + [char]0))
    }
    if ($null -ne $value.rtf) {
        $formats.Add([ClipboardStatus]::RegisterClipboardFormat('Rich Text Format'))
        $values.Add([System.Text.Encoding]::UTF8.GetBytes($value.rtf + [char]0))
    }
    if ($null -ne $value.image) {
        $image = [System.Drawing.Bitmap]::FromFile($value.image)
        try {
            $formats.Add([ClipboardStatus]::RegisterClipboardFormat('PNG'))
            $values.Add([System.IO.File]::ReadAllBytes($value.image))
            $bitmap = [System.IO.MemoryStream]::new()
            try {
                $image.Save($bitmap, [System.Drawing.Imaging.ImageFormat]::Bmp)
                $formats.Add(8)
                $values.Add([byte[]]$bitmap.ToArray()[14..($bitmap.Length - 1)])
            } finally { $bitmap.Dispose() }
        } finally { $image.Dispose() }
    }
    if ($null -ne $value.files) {
        $drop = [byte[]]::new(20)
        $drop[0] = 20; $drop[16] = 1
        $formats.Add(15)
        $values.Add([byte[]]($drop + [System.Text.Encoding]::Unicode.GetBytes(($value.files -join [char]0) + [char]0 + [char]0)))
    }
    # Eager native formats avoid OLE delayed rendering during fixture process teardown.
    $form = [System.Windows.Forms.Form]::new()
    try { [ClipboardStatus]::Write($form.Handle, $formats.ToArray(), $values.ToArray()) }
    finally { $form.Dispose() }
} else {
    $data = [System.Windows.Forms.Clipboard]::GetDataObject()
    $result = @{ text = $null; html = $null; rtf = $null; files = @(); image = $null }
    if ($data.GetDataPresent([System.Windows.Forms.DataFormats]::UnicodeText)) { $result.text = $data.GetData([System.Windows.Forms.DataFormats]::UnicodeText) }
    if ($data.GetDataPresent([System.Windows.Forms.DataFormats]::Html)) {
        # Concurrent clipboard ownership can yield an empty OLE copy despite intact native HTML.
        $retries = 0
        $result.html = [ClipboardStatus]::ReadHtml($data, [ref]$retries)
        if ([string]::IsNullOrEmpty($result.html)) {
            $raw = [ClipboardStatus]::Read([ClipboardStatus]::RegisterClipboardFormat('HTML Format'))
            $result.htmlDiagnostic = @{ size = $raw.Length; bytes = [Convert]::ToBase64String($raw) }
        }
    }
    if ($data.GetDataPresent([System.Windows.Forms.DataFormats]::Rtf)) { $result.rtf = $data.GetData([System.Windows.Forms.DataFormats]::Rtf) }
    if ($data.GetDataPresent([System.Windows.Forms.DataFormats]::FileDrop)) { $result.files = @($data.GetData([System.Windows.Forms.DataFormats]::FileDrop)) }
    if ($data.GetDataPresent('PNG')) {
        $stream = $data.GetData('PNG')
        $image = [System.Drawing.Bitmap]::FromStream($stream)
        $pixel = $image.GetPixel(0, 0)
        $result.image = @{ width = $image.Width; height = $image.Height; pixel = @($pixel.R, $pixel.G, $pixel.B, $pixel.A) }
        $image.Dispose()
    }
    $result | ConvertTo-Json -Compress -Depth 8
}
