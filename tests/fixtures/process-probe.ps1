param([string]$OutputPath)
$source = @'
using System;
using System.IO;
using System.Net;
using System.Net.Sockets;
using System.Windows.Forms;

public class SolProcessProbe {
  [STAThread]
  public static void Main(string[] args) {
    string root = Path.GetDirectoryName(Application.ExecutablePath);
    var tcp = new TcpListener(IPAddress.Loopback, 0);
    var udp = new UdpClient(new IPEndPoint(IPAddress.Loopback, 0));
    tcp.Start();
    TcpListener tcp6 = null;
    UdpClient udp6 = null;
    int tcp6Port = 0, udp6Port = 0;
    if (Socket.OSSupportsIPv6) {
      tcp6 = new TcpListener(IPAddress.IPv6Loopback, 0);
      tcp6.Start();
      udp6 = new UdpClient(new IPEndPoint(IPAddress.IPv6Loopback, 0));
      tcp6Port = ((IPEndPoint)tcp6.LocalEndpoint).Port;
      udp6Port = ((IPEndPoint)udp6.Client.LocalEndPoint).Port;
    }
    var form = new Form { ShowInTaskbar = false, Opacity = 0.01,
      FormBorderStyle = FormBorderStyle.None, Size = new System.Drawing.Size(1, 1),
      StartPosition = FormStartPosition.Manual, Location = new System.Drawing.Point(-32000, -32000),
      Text = "Sol process test probe" };
    form.Load += delegate {
      File.WriteAllText(Path.Combine(root, "process.ready"),
        String.Join(",", ((IPEndPoint)tcp.LocalEndpoint).Port,
          ((IPEndPoint)udp.Client.LocalEndPoint).Port, tcp6Port, udp6Port));
    };
    form.FormClosing += delegate(object sender, FormClosingEventArgs e) {
      File.WriteAllText(Path.Combine(root, "process.requested"), "requested");
      e.Cancel = args.Length > 0 && args[0] == "ignore-close";
    };
    form.FormClosed += delegate { File.WriteAllText(Path.Combine(root, "process.closed"), "closed"); };
    Application.Run(form);
    tcp.Stop(); udp.Close();
    if (tcp6 != null) tcp6.Stop();
    if (udp6 != null) udp6.Close();
  }
}
'@
Add-Type -TypeDefinition $source -ReferencedAssemblies System.Windows.Forms,System.Drawing,System -OutputAssembly $OutputPath -OutputType WindowsApplication
