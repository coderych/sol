param([string]$OutputPath)
$ErrorActionPreference = 'Stop'
$source = @'
using System;
using System.IO;
using System.Collections.Generic;
using System.Drawing;
using System.Windows.Forms;
using System.Runtime.InteropServices;
using System.Web.Script.Serialization;
public class ClipboardTarget {
  [DllImport("user32.dll")] static extern IntPtr SetProcessDpiAwarenessContext(IntPtr context);
  [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr window,IntPtr after,int x,int y,int width,int height,uint flags);
  [DllImport("user32.dll")] static extern void mouse_event(uint flags,uint x,uint y,uint data,UIntPtr extra);
  class Box : RichTextBox {
    public string Root;
    protected override void OnKeyDown(KeyEventArgs e) {
      if (e.Control && e.KeyCode == Keys.V) {
        e.Handled = true; e.SuppressKeyPress = true;
        var data = Clipboard.GetDataObject();
        var result = new Dictionary<string, object>();
        if (data.GetDataPresent(DataFormats.UnicodeText) || data.GetDataPresent(DataFormats.Rtf)) Paste();
        result["text"] = Text;
        result["html"] = data.GetData(DataFormats.Html);
        result["rtf"] = data.GetData(DataFormats.Rtf);
        var files = new List<object>();
        if (data.GetDataPresent(DataFormats.FileDrop)) {
          foreach (string path in (string[])data.GetData(DataFormats.FileDrop)) {
            files.Add(new { name=Path.GetFileName(path), path=path, directory=Directory.Exists(path),
              bytes=File.Exists(path) ? Convert.ToBase64String(File.ReadAllBytes(path)) : null });
          }
        }
        result["files"] = files;
        if (data.GetDataPresent("PNG")) {
          using (var image = new Bitmap((Stream)data.GetData("PNG"))) {
            var pixel=image.GetPixel(0,0);
            result["image"] = new { width=image.Width,height=image.Height,pixel=new int[] {pixel.R,pixel.G,pixel.B,pixel.A} };
          }
        }
        File.WriteAllText(Path.Combine(Root,"target.paste.json"),new JavaScriptSerializer().Serialize(result));
      } else base.OnKeyDown(e);
    }
  }
  [STAThread] public static void Main() {
    SetProcessDpiAwarenessContext(new IntPtr(-4));
    string root=Path.GetDirectoryName(Application.ExecutablePath);
    var area=Screen.PrimaryScreen.WorkingArea;
    var form=new Form { Text="Sol clipboard test target",ShowInTaskbar=false,Size=new Size(400,180),TopMost=true,
      StartPosition=FormStartPosition.Manual,Location=new Point(area.X+100,area.Y+100) };
    var box=new Box { Root=root,Dock=DockStyle.Fill };
    form.Controls.Add(box);
    var timer=new Timer { Interval=100 };
    timer.Tick += delegate {
      if (GetForegroundWindow()!=form.Handle) {
        SetWindowPos(form.Handle,new IntPtr(-1),0,0,0,0,0x13);
        var cursor=Cursor.Position;
        Cursor.Position=box.PointToScreen(new Point(20,20));
        mouse_event(2,0,0,0,UIntPtr.Zero); mouse_event(4,0,0,0,UIntPtr.Zero);
        Cursor.Position=cursor;
        return;
      }
      form.TopMost=false;
      box.Focus();
      File.WriteAllText(Path.Combine(root,"target.ready"),form.Handle.ToString());
      timer.Stop();
    };
    form.Shown += delegate { form.Activate(); box.Focus(); timer.Start(); };
    Application.Run(form);
  }
}
'@
Add-Type -TypeDefinition $source -ReferencedAssemblies System.Windows.Forms,System.Drawing,System,System.Web.Extensions -OutputAssembly $OutputPath -OutputType WindowsApplication
