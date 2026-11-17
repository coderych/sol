param([string]$Directory)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$source = @'
using System;
using System.IO;
using System.Drawing;
using System.Windows.Forms;
using System.Runtime.InteropServices;
public static class ScrollTarget {
  [DllImport("user32.dll")] static extern IntPtr SetProcessDpiAwarenessContext(IntPtr context);
  [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr window);
  [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] static extern void keybd_event(byte key,byte scan,uint flags,UIntPtr extra);
  [DllImport("user32.dll")] static extern void mouse_event(uint flags,uint x,uint y,uint data,UIntPtr extra);
  class Target : Form {
    public int Offset;
    public readonly Bitmap Content = new Bitmap(480,1600);
    public Target() {
      DoubleBuffered=true;
      for(int y=0;y<1600;y++) for(int x=0;x<480;x++) Content.SetPixel(x,y,Color.FromArgb(y%251,(x*17+y*7)%253,y/251));
    }
    void Advance(int distance) { Offset=Math.Max(0,Math.Min(1328,Offset+distance)); Invalidate(); Update(); }
    protected override void OnMouseWheel(MouseEventArgs e) { Advance(e.Delta < 0 ? 96 : -96); }
    protected override void OnKeyDown(KeyEventArgs e) { if(e.KeyCode==Keys.Down)Advance(96); if(e.KeyCode==Keys.Up)Advance(-96); base.OnKeyDown(e); }
    protected override void OnPaint(PaintEventArgs e) {
      e.Graphics.Clear(Color.FromArgb(9,8,7));
      e.Graphics.DrawImage(Content,new Rectangle(0,24,480,272),new Rectangle(0,Offset,480,272),GraphicsUnit.Pixel);
    }
    protected override void Dispose(bool disposing) { if(disposing)Content.Dispose(); base.Dispose(disposing); }
  }
  public static void Run(string directory) {
    SetProcessDpiAwarenessContext(new IntPtr(-4));
    Application.EnableVisualStyles();
    using(var form=new Target()) using(var timer=new Timer()) {
      var area=Screen.PrimaryScreen.WorkingArea;
      form.Text="Sol Scroll Pixel Target"; form.FormBorderStyle=FormBorderStyle.None;
      form.StartPosition=FormStartPosition.Manual; form.Location=new Point(area.X+120,area.Y+120);
      form.ClientSize=new Size(480,320); form.TopMost=true; form.ShowInTaskbar=false;
      form.Shown+=(sender,args)=>File.WriteAllText(Path.Combine(directory,"ready"),"ready");
      timer.Interval=50;
      timer.Tick+=(sender,args)=> {
        if(File.Exists(Path.Combine(directory,"stop"))) { form.Close(); return; }
        var command=Path.Combine(directory,"command"); if(!File.Exists(command))return;
        var action=File.ReadAllText(command); File.Delete(command);
        if(action=="move")form.Left+=80;
        if(action=="down"||action=="up"||action=="escape") {
          form.Activate(); SetForegroundWindow(form.Handle);
          if(GetForegroundWindow()!=form.Handle) {
            var cursor=Cursor.Position; Cursor.Position=form.PointToScreen(new Point(40,40));
            mouse_event(2,0,0,0,UIntPtr.Zero); mouse_event(4,0,0,0,UIntPtr.Zero); Cursor.Position=cursor;
          }
          if(GetForegroundWindow()!=form.Handle) throw new InvalidOperationException("Scroll target did not receive foreground");
          byte key=(byte)(action=="down"?40:action=="up"?38:27);
          keybd_event(key,0,0,UIntPtr.Zero); keybd_event(key,0,2,UIntPtr.Zero);
        }
        File.WriteAllText(Path.Combine(directory,"ack"),action);
      };
      timer.Start(); Application.Run(form);
    }
  }
}
'@
Add-Type -TypeDefinition $source -ReferencedAssemblies System.Windows.Forms, System.Drawing
[ScrollTarget]::Run($Directory)
