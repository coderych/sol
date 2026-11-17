param([string]$Directory)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing, System.Web.Extensions
$source = @'
using System;
using System.IO;
using System.Drawing;
using System.Windows.Forms;
using System.Runtime.InteropServices;
public static class ScreenTarget {
  [DllImport("user32.dll")] static extern IntPtr SetProcessDpiAwarenessContext(IntPtr context);
  class Target : Form {
    protected override void OnPaint(PaintEventArgs e) {
      var colors = new[] { Color.FromArgb(240,32,16), Color.FromArgb(16,192,64), Color.FromArgb(32,64,224), Color.FromArgb(240,208,32) };
      for (int i=0;i<4;i++) using(var brush=new SolidBrush(colors[i])) e.Graphics.FillRectangle(brush,(i%2)*320,(i/2)*240,320,240);
    }
  }
  public static void Run(string directory) {
    SetProcessDpiAwarenessContext(new IntPtr(-4));
    Application.EnableVisualStyles();
    using(var form=new Target()) using(var timer=new Timer()) {
      form.Text="Sol Screen Pixel Target";
      form.FormBorderStyle=FormBorderStyle.None;
      form.StartPosition=FormStartPosition.Manual;
      var area=Screen.PrimaryScreen.WorkingArea;
      form.Location=new Point(area.X+120,area.Y+120);
      form.ClientSize=new Size(640,480);
      form.TopMost=true;
      form.ShowInTaskbar=false;
      form.Shown+=(sender,args)=>File.WriteAllText(Path.Combine(directory,"screen-ready"),"ready");
      timer.Interval=50;
      timer.Tick+=(sender,args)=> {
        if(File.Exists(Path.Combine(directory,"screen-stop"))) { form.Close(); return; }
        var command=Path.Combine(directory,"screen-command");
        if(!File.Exists(command))return;
        var action=File.ReadAllText(command);File.Delete(command);
        if(action=="move")form.Left+=80;
        if(action=="minimize")form.WindowState=FormWindowState.Minimized;
        File.WriteAllText(Path.Combine(directory,"screen-ack"),action);
      };
      timer.Start();Application.Run(form);
    }
  }
}
'@
Add-Type -TypeDefinition $source -ReferencedAssemblies System.Windows.Forms, System.Drawing
[ScreenTarget]::Run($Directory)
