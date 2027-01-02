using System;
using System.Diagnostics;
using System.Drawing;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Text.RegularExpressions;
using System.Windows.Forms;
using Microsoft.Win32;

partial class Install {
    static string T(string zh, string en) {
        return CultureInfo.CurrentUICulture.TwoLetterISOLanguageName == "zh" ? zh : en;
    }

    // The installer owns the transaction and mutex. Do not take the lock while
    // waiting for it, and never interpret a failed repair as consent to remove.
    static int Maintain(string[] args) {
        bool silent = args.Contains("/S");
        try {
            string root = Path.GetFullPath(args[1]).TrimEnd('\\');
            string mode = "", setup = null, add = "";
            foreach (var arg in args.Skip(2)) {
                if (arg == "/S") continue;
                if (arg.StartsWith("/SETUP=", StringComparison.OrdinalIgnoreCase) && setup == null)
                    setup = arg.Substring(7);
                else if (arg.StartsWith("/ADD=", StringComparison.OrdinalIgnoreCase) && add == "" &&
                         Regex.IsMatch(arg.Substring(5), @"\A[a-z0-9]+(,[a-z0-9]+)*\z"))
                    add = arg.Substring(5);
                else if (mode == "" && (Eq.Equals(arg,"/REPAIR") || Eq.Equals(arg,"/MODIFY")))
                    mode = arg.ToUpperInvariant();
                else throw new ArgumentException("uninstall.exe [/REPAIR | /MODIFY] [/SETUP=...] [/ADD=...]");
            }
            if (silent && mode == "" && setup == null && add == "") return 10;
            if (add != "" && mode == "") mode = "/REPAIR";
            if ((silent && mode != "/REPAIR") || (mode == "/MODIFY" && add != ""))
                throw new ArgumentException("Use /REPAIR for unattended maintenance.");
            Application.EnableVisualStyles();
            if (mode == "") mode = Choose(root, ref setup);
            if (mode == "remove") return 10;
            if (mode == "") return 0;
            CheckDirectory(root);
            var state = Path.Combine(root, State);
            if (!File.Exists(state)) throw new IOException(T("安装清单缺失，请先备份安装目录。", "Missing installation record. Back up the installation first."));
            string pinned = null;
            if (setup == null && !File.ReadLines(state).First().Contains("portable")) {
                using (var key = Registry.CurrentUser.OpenSubKey(Apps)) {
                    if (key != null && Same((string)key.GetValue("InstallLocation",""),root)) {
                        var path = (string)key.GetValue("SetupPath");
                        var hash = (string)key.GetValue("SetupHash");
                        if (File.Exists(path) && Hash(path) == hash) {
                            setup = path;
                            pinned = hash;
                        }
                    }
                }
            }
            if (setup == null) {
                if (silent) throw new IOException("Supply /SETUP= with the full installer path.");
                setup = Browse();
                if (setup == null) return 0;
            }
            if (!Regex.IsMatch(setup, @"\A[A-Za-z]:\\") || !setup.EndsWith(".exe",StringComparison.OrdinalIgnoreCase))
                throw new IOException("Expected an absolute local installer path.");
            setup = Path.GetFullPath(setup);
            // Keep the verified file open until the process exits.
            using (var stream = File.OpenRead(setup)) {
                var info = FileVersionInfo.GetVersionInfo(setup);
                var installed = FileVersionInfo.GetVersionInfo(Path.Combine(root,"uninstall.exe"));
                Version current, candidate;
                if (info.ProductName != "fsh" || info.FileDescription != "fsh setup and uninstall" ||
                    !Version.TryParse(installed.ProductVersion, out current) ||
                    !Version.TryParse(info.ProductVersion, out candidate) || candidate < current ||
                    stream.Length <= new FileInfo(Path.Combine(root,"uninstall.exe")).Length ||
                    (pinned != null && Hash(setup) != pinned))
                    throw new IOException(T("请选择同版或更新版本的 fsh 安装包。", "Choose an fsh installer of the same or newer version."));
                var options = "/MAINTAIN" + (mode == "/MODIFY" ? "" : " /S") +
                    (add == "" ? "" : " /ADD=" + add) + " /D=" + root;
                if (options.Length + setup.Length > 950) throw new IOException("Maintenance command too long.");
                using (var process = Process.Start(new ProcessStartInfo(setup, options) {
                    UseShellExecute = false, WorkingDirectory = AppDomain.CurrentDomain.BaseDirectory
                })) {
                    process.WaitForExit();
                    if (process.ExitCode != 0) {
                        if (mode == "/MODIFY") return 1;
                        throw new IOException(T("修复失败。请关闭正在使用的程序，检查文件是否被修改或工具名是否有效。",
                            "Repair failed. Close running programs and check changed files and tool names."));
                    }
                }
            }
            if (!silent && mode == "/REPAIR")
                MessageBox.Show(T("已恢复所选组件。", "Selected components restored."), "fsh");
            return 0;
        } catch (Exception e) {
            if (!silent) MessageBox.Show(e.Message, "fsh", MessageBoxButtons.OK, MessageBoxIcon.Error);
            return 1;
        }
    }

    static string Browse() {
        using (var dialog = new OpenFileDialog {
            Title = T("选择可信的 fsh 安装包", "Choose a trusted fsh installer"),
            Filter = "fsh setup (*.exe)|*.exe", RestoreDirectory = true
        }) return dialog.ShowDialog() == DialogResult.OK ? dialog.FileName : null;
    }

    static string Choose(string root, ref string setup) {
        using (var form = new Form {
            Text = T("维护 fsh", "Maintain fsh"), StartPosition = FormStartPosition.CenterScreen,
            Font = SystemFonts.MessageBoxFont, AutoScaleMode = AutoScaleMode.Dpi,
            ClientSize = new Size(490, 292), FormBorderStyle = FormBorderStyle.FixedDialog,
            MaximizeBox = false, MinimizeBox = false
        }) {
            var path = new Label { Left=18, Top=14, Width=450, Height=23, Text=root, AutoEllipsis=true };
            var repair = new RadioButton { Left=18, Top=44, Width=450, Height=30, Checked=true,
                Text=T("修复   恢复缺失文件，保留工具选择", "Repair   Restore missing files and keep selected tools") };
            var modify = new RadioButton { Left=18, Top=78, Width=450, Height=30,
                Text=T("修改工具   增加或移除工具", "Modify tools   Add or remove commands") };
            var remove = new RadioButton { Left=18, Top=112, Width=450, Height=30,
                Text=T("卸载   移除 fsh 和受管理的工具", "Uninstall   Remove fsh and managed tools") };
            var hint = new Label { Left=20, Top=156, Width=450, Height=42,
                Text=T("默认使用原安装包。如需新增版本中的工具，请选择可信的新版 setup.exe。",
                       "Uses the original installer. For newly available tools, select a trusted newer setup.exe.") };
            var browse = new Button { Left=18, Top=198, Width=450, Height=30, AutoEllipsis=true,
                Text=setup ?? T("选择其他安装包…","Choose another installer…") };
            string chosen = setup;
            browse.Click += delegate {
                string file = Browse();
                if (file != null) { chosen = file; browse.Text = file; modify.Checked = true; }
            };
            remove.CheckedChanged += delegate { browse.Enabled = !remove.Checked; hint.Enabled = !remove.Checked; };
            var ok = new Button { Left=266, Top=246, Width=98, Height=30,
                Text=T("继续","Continue"), DialogResult=DialogResult.OK };
            var cancel = new Button { Left=370, Top=246, Width=98, Height=30,
                Text=T("取消","Cancel"), DialogResult=DialogResult.Cancel };
            form.Controls.AddRange(new Control[]{path,repair,modify,remove,hint,browse,ok,cancel});
            form.AcceptButton = ok;
            form.CancelButton = cancel;
            if (form.ShowDialog() != DialogResult.OK) return "";
            setup = chosen;
            return remove.Checked ? "remove" : modify.Checked ? "/MODIFY" : "/REPAIR";
        }
    }
}
