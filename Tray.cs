using WinForms = System.Windows.Forms;

namespace ClaudeProfiles;

/// <summary>Icon in the notification area: right-click to switch profiles.</summary>
public sealed class Tray : IDisposable
{
    readonly WinForms.NotifyIcon icon;
    readonly MainWindow window;
    readonly Config config;
    bool hintShown;

    public Tray(MainWindow window, Config config)
    {
        this.window = window;
        this.config = config;

        using var stream = typeof(Tray).Assembly.GetManifestResourceStream("app.ico")!;
        icon = new WinForms.NotifyIcon
        {
            Icon = new System.Drawing.Icon(stream, WinForms.SystemInformation.SmallIconSize),
            Text = "Claude Profiles",
            ContextMenuStrip = new WinForms.ContextMenuStrip(),
            Visible = true,
        };
        icon.ContextMenuStrip.Opening += (_, e) => { Build(); e.Cancel = false; };
        icon.MouseClick += (_, e) => { if (e.Button == WinForms.MouseButtons.Left) window.ShowAndActivate(); };
        icon.BalloonTipClicked += (_, _) => window.ShowAndActivate();

        window.HiddenToTray += () =>
        {
            if (hintShown) return;
            hintShown = true;
            icon.ShowBalloonTip(4000, "Claude Profiles", "Draait verder in het systeemvak. Rechtsklik op het pictogram om te wisselen.", WinForms.ToolTipIcon.Info);
        };
    }

    void Build()
    {
        var menu = icon.ContextMenuStrip!;
        menu.Items.Clear();

        List<ClaudeApp.Instance> running;
        try { running = ClaudeApp.GetRunning(); }
        catch (Exception ex) { Log.Error("Systeemvakmenu: draaiende Claude-vensters lezen mislukt.", ex); running = []; }

        menu.Items.Add(new WinForms.ToolStripMenuItem("Wisselen naar:") { Enabled = false });
        foreach (var p in config.Profiles)
        {
            var profile = p;
            var item = new WinForms.ToolStripMenuItem(p.Name) { Checked = Actions.IsRunning(p, running) };
            item.Click += async (_, _) => await window.OpenAsync(profile, closeOthers: true);
            menu.Items.Add(item);
        }
        if (config.Profiles.Count == 0) menu.Items.Add(new WinForms.ToolStripMenuItem("(geen profielen)") { Enabled = false });

        menu.Items.Add(new WinForms.ToolStripSeparator());

        var open = new WinForms.ToolStripMenuItem("Venster openen");
        open.Font = new System.Drawing.Font(open.Font, System.Drawing.FontStyle.Bold);
        open.Click += (_, _) => window.ShowAndActivate();
        menu.Items.Add(open);

        var autostart = new WinForms.ToolStripMenuItem("Starten met Windows") { Checked = Autostart.Enabled };
        autostart.Click += (_, _) =>
        {
            try { Autostart.Enabled = !Autostart.Enabled; }
            catch (Exception ex) { Dialogs.Error(null, "Starten met Windows instellen mislukt: " + ex.Message, ex); }
        };
        menu.Items.Add(autostart);

        var log = new WinForms.ToolStripMenuItem(Log.ErrorCount > 0 ? $"Logboek openen ({Log.ErrorCount} fout(en))" : "Logboek openen");
        log.Click += (_, _) =>
        {
            try { Log.Open(); }
            catch (Exception ex) { Dialogs.Error(null, "Logboek openen mislukt: " + ex.Message, ex); }
        };
        menu.Items.Add(log);

        var exit = new WinForms.ToolStripMenuItem("Afsluiten");
        exit.Click += (_, _) => Exit();
        menu.Items.Add(exit);
    }

    public void Exit()
    {
        window.ExitRequested = true;
        window.Close();
        Dispose();
        System.Windows.Application.Current.Shutdown();
    }

    public void Dispose()
    {
        icon.Visible = false;
        icon.Dispose();
    }
}
