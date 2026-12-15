using System.Collections.ObjectModel;
using System.ComponentModel;
using System.Diagnostics;
using System.Runtime.CompilerServices;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Media;
using System.Windows.Threading;

namespace ClaudeProfiles;

/// <summary>One card in the list: a saved profile, or a running instance that is not saved yet.</summary>
public sealed class Row : INotifyPropertyChanged
{
    public Profile? Profile { get; init; }
    string dir = "";
    /// <summary>Data folder. Updated on every refresh: the default profile's folder can move when Claude updates.</summary>
    public string Dir { get => dir; set { if (Set(ref dir, value)) Changed(nameof(Folder), nameof(FullFolder)); } }

    string name = "";
    bool running;
    List<CheckResult> checks = [];

    public string Name { get => name; set => Set(ref name, value); }
    public bool Running { get => running; set { if (Set(ref running, value)) Changed(nameof(DotBrush), nameof(StatusText), nameof(ActionText), nameof(ActionGlyph), nameof(ActionIsPrimary), nameof(ActionIsFocus), nameof(StopTip)); } }
    bool folderExists;
    public bool FolderExists { get => folderExists; set => Set(ref folderExists, value); }
    public List<CheckResult> Checks { get => checks; set { checks = value; Changed(nameof(HasProblem), nameof(ProblemBrush), nameof(ProblemTip)); } }

    public bool IsSaved => Profile != null;
    public string Folder => Paths.Pretty(Dir);
    public string FullFolder => Dir;
    public Brush DotBrush => Running ? Dialogs.Green : Dialogs.Gray;
    public string StatusText => !IsSaved ? "Draait · niet opgeslagen" : Running ? "Draait" : "Gesloten";
    public string ActionText => !IsSaved ? "Opslaan als profiel" : Running ? "Naar voren" : "Openen";
    public string ActionGlyph => !IsSaved ? "" : ""; // Save / Play
    /// <summary>Filled button when the action starts or saves something; a quiet one when it only brings the window forward.</summary>
    public bool ActionIsPrimary => !IsSaved || !Running;
    public bool ActionIsFocus => !ActionIsPrimary;
    public string StopTip => Running ? "Sluiten" : "Sluiten (draait niet)";

    Level Worst => checks.Count == 0 ? Level.Ok : checks.Max(c => c.Level);
    public bool HasProblem => Worst != Level.Ok;
    public Brush ProblemBrush => Dialogs.BrushFor(Worst);
    public string ProblemTip => string.Join("\n", checks.Where(c => c.Level != Level.Ok).Select(c => c.Message)) + "\n\nKlik voor alle controles.";

    public event PropertyChangedEventHandler? PropertyChanged;
    void Changed(params string[] names) { foreach (var n in names) PropertyChanged?.Invoke(this, new(n)); }
    bool Set<T>(ref T field, T value, [CallerMemberName] string? prop = null)
    {
        if (EqualityComparer<T>.Default.Equals(field, value)) return false;
        field = value;
        Changed(prop!);
        return true;
    }
}

public partial class MainWindow : Window
{
    readonly Config config;
    readonly ObservableCollection<Row> rows = [];
    readonly DispatcherTimer timer = new() { Interval = TimeSpan.FromSeconds(3) };
    readonly DispatcherTimer statusClear = new() { Interval = TimeSpan.FromSeconds(5) };

    string? exe;
    string? lastRefreshError;
    /// <summary>Last logged check problems per profile, so a problem is logged when it appears, not on every refresh.</summary>
    readonly Dictionary<Profile, string> loggedChecks = [];
    bool exeSearched, refreshing, refreshAgain, busy;

    /// <summary>Set by the tray icon when the program really exits; otherwise closing only hides the window.</summary>
    public bool ExitRequested { get; set; }
    public event Action? HiddenToTray;
    public string? ClaudeExe => exe;

    public MainWindow(Config config)
    {
        InitializeComponent();
        this.config = config;
        List.ItemsSource = rows;
        ShowAutostart();
        ShowLogState();
        Log.ErrorLogged += () => Dispatcher.BeginInvoke(ShowLogState);

        timer.Tick += async (_, _) => { if (IsVisible && WindowState != WindowState.Minimized) await RefreshAsync(); };
        timer.Start();
        statusClear.Tick += (_, _) => { statusClear.Stop(); if (!busy) StatusText.Text = ""; };
        IsVisibleChanged += async (_, _) => { if (IsVisible) { ShowAutostart(); await RefreshAsync(); } };
        Closing += (_, e) =>
        {
            if (ExitRequested) return;
            e.Cancel = true;
            Hide();
            HiddenToTray?.Invoke();
        };
    }

    public void ShowAndActivate()
    {
        Show();
        if (WindowState == WindowState.Minimized) WindowState = WindowState.Normal;
        Activate();
        Topmost = true; Topmost = false; // bring to front reliably
    }

    Window? Owner_ => Dialogs.Visible(this);

    void Flash(string message)
    {
        StatusText.Text = message;
        statusClear.Stop();
        statusClear.Start();
    }

    // ------------------------------------------------------------ refresh

    public async Task RefreshAsync(bool findExe = false)
    {
        if (refreshing) { refreshAgain = true; return; }
        refreshing = true;
        try
        {
            do
            {
                refreshAgain = false;
                var profiles = config.Profiles.ToList();
                var snapshot = new Config { ClaudeExe = config.ClaudeExe, Profiles = profiles };
                bool search = findExe || !exeSearched;
                exeSearched = true;
                findExe = false;
                var known = exe;

                var (running, foundExe, checks) = await Task.Run(() =>
                {
                    var running = ClaudeApp.GetRunning();
                    var e = search ? ClaudeApp.FindExe(snapshot.ClaudeExe) : known;
                    e ??= running.Select(r => r.ExePath).FirstOrDefault(p => p.Length > 0);
                    var checks = profiles.Select(p => ProfileChecks.Run(p, snapshot, e)).ToList();
                    return (running, e, checks);
                });
                if (foundExe != exe) Log.Info("Claude.exe: " + (foundExe ?? "niet gevonden"));
                exe = foundExe;
                Apply(profiles, running, checks);
                lastRefreshError = null;
            } while (refreshAgain);
        }
        catch (Exception ex)
        {
            Flash("Status lezen mislukt: " + ex.Message);
            // Refresh runs every few seconds: log a failure once, not every time.
            if (ex.Message != lastRefreshError) Log.Error("Status lezen mislukt.", ex);
            lastRefreshError = ex.Message;
        }
        finally { refreshing = false; }
    }

    void Apply(List<Profile> profiles, List<ClaudeApp.Instance> running, List<List<CheckResult>> checks)
    {
        var wanted = new List<Row>();
        for (int i = 0; i < profiles.Count; i++)
        {
            var p = profiles[i];
            if (!config.Profiles.Contains(p)) continue; // removed while refreshing
            var row = rows.FirstOrDefault(r => r.Profile == p) ?? new Row { Profile = p, Dir = p.FullDataDir };
            row.Name = p.Name;
            row.Dir = p.FullDataDir;
            row.Running = Actions.IsRunning(p, running);
            row.FolderExists = Directory.Exists(row.Dir);
            row.Checks = checks[i];
            LogCheckChanges(p, checks[i]);
            wanted.Add(row);
        }
        foreach (var inst in running.Where(r => config.FindByDir(r.DataDir) == null).DistinctBy(r => r.DataDir.ToLowerInvariant()))
        {
            var row = rows.FirstOrDefault(r => r.Profile == null && Paths.Same(r.Dir, inst.DataDir)) ?? new Row { Dir = inst.DataDir };
            row.Name = Path.GetFileName(inst.DataDir);
            row.Running = true;
            wanted.Add(row);
        }
        if (!rows.SequenceEqual(wanted))
        {
            rows.Clear();
            foreach (var r in wanted) rows.Add(r);
        }
    }

    void LogCheckChanges(Profile p, List<CheckResult> results)
    {
        var problems = string.Join(" | ", results.Where(r => r.Level != Level.Ok).Select(r => $"{r.Level}: {r.Message}"));
        if (loggedChecks.TryGetValue(p, out var before) ? before == problems : problems.Length == 0)
        {
            loggedChecks[p] = problems;
            return;
        }
        loggedChecks[p] = problems;
        if (problems.Length == 0) Log.Info($"Controles '{p.Name}': weer in orde.");
        else if (results.Any(r => r.Level == Level.Error)) Log.Error($"Controles '{p.Name}': {problems}");
        else Log.Warn($"Controles '{p.Name}': {problems}");
    }

    /// <summary>Runs slow work (stopping Claude can take seconds) off the UI thread with a status message.</summary>
    async Task<bool> Busy(string message, Action work)
    {
        busy = true;
        Root.IsEnabled = false;
        statusClear.Stop();
        StatusText.Text = message;
        try
        {
            await Task.Run(work);
            StatusText.Text = "";
            return true;
        }
        catch (Exception ex) when (ex is UserError or IOException or UnauthorizedAccessException or InvalidOperationException or System.ComponentModel.Win32Exception)
        {
            StatusText.Text = "";
            Dialogs.Error(Owner_, ex.Message, ex);
            return false;
        }
        finally
        {
            busy = false;
            Root.IsEnabled = true;
            await RefreshAsync();
        }
    }

    bool Try(Action action)
    {
        try { action(); return true; }
        catch (Exception ex) when (ex is UserError or IOException or UnauthorizedAccessException)
        {
            Dialogs.Error(Owner_, ex.Message, ex);
            return false;
        }
    }

    // ------------------------------------------------------------ actions (also used by the tray icon)

    public async Task OpenAsync(Profile p, bool closeOthers, bool skipChecks = false)
    {
        if (busy) return;
        if (exe == null) await RefreshAsync(findExe: true);
        if (exe is not { } claude)
        {
            Dialogs.Error(Owner_, "Claude.exe niet gevonden. Is Claude Desktop geïnstalleerd?\n\nJe kunt het pad zelf instellen als \"claudeExe\" in:\n" + ProfileStore.FilePath);
            return;
        }

        var running = await Task.Run(ClaudeApp.GetRunning);
        bool already = Actions.IsRunning(p, running);
        var others = closeOthers ? running.Where(r => !Paths.Same(r.DataDir, p.FullDataDir)).ToList() : [];

        if (!already && !skipChecks)
        {
            var errors = ProfileChecks.Run(p, config, claude).Where(c => c.Level == Level.Error).ToList();
            if (errors.Count > 0 && !Dialogs.Confirm(Owner_, "Problemen gevonden",
                    $"'{p.Name}' heeft problemen:\n\n" + string.Join("\n", errors.Select(e => "✘ " + e.Message)) + "\n\nToch starten?",
                    "Toch starten", "Annuleren"))
                return;
        }

        string what = others.Count > 0 ? $"Andere profielen sluiten en '{p.Name}' starten…" : already ? $"'{p.Name}' naar voren halen…" : $"'{p.Name}' starten…";
        if (await Busy(what, () => Actions.Launch(claude, p, closeOthers)))
            Flash(already ? $"'{p.Name}' staat vooraan." : $"'{p.Name}' gestart.");
    }

    public async Task CloseProfileAsync(Profile p)
    {
        if (busy) return;
        bool wasRunning = false;
        if (await Busy($"'{p.Name}' sluiten…", () => wasRunning = Actions.Close(p)))
            Flash(wasRunning ? $"'{p.Name}' gesloten." : $"'{p.Name}' draaide niet.");
    }

    async Task AddAsync()
    {
        var name = Dialogs.Prompt(Owner_, "Account toevoegen",
            "Naam voor het nieuwe account (bijvoorbeeld je e-mailadres of 'Werk'):", ok: "Toevoegen");
        if (name == null) return;

        Profile? p = null;
        if (!Try(() => p = Actions.Add(config, name)) || p == null) return;
        await RefreshAsync();

        if (Dialogs.Confirm(Owner_, "Account toevoegen",
                $"Profiel '{p.Name}' is aangemaakt in {Paths.Pretty(p.FullDataDir)}.\n\nClaude opent dan met een leeg profiel. Log daar in met dit account.\n\nNu openen?",
                "Nu openen", "Later"))
            await OpenAsync(p, closeOthers: false, skipChecks: true);
    }

    async Task SaveRunningAsync(Row row)
    {
        var name = Dialogs.Prompt(Owner_, "Profiel opslaan",
            $"Er draait een Claude met de map {row.Folder}.\nOnder welke naam wil je deze opslaan?", ok: "Opslaan");
        if (name == null) return;
        if (Try(() => Actions.SaveFolder(config, name, row.Dir))) Flash($"'{name}' opgeslagen.");
        await RefreshAsync();
    }

    async Task RenameAsync(Profile p)
    {
        var name = Dialogs.Prompt(Owner_, "Hernoemen", "Nieuwe naam:", p.Name, ok: "Hernoemen");
        if (name == null || name == p.Name) return;
        Try(() => Actions.Rename(config, p, name));
        await RefreshAsync();
    }

    async Task RemoveAsync(Profile p)
    {
        if (Actions.IsRunning(p, await Task.Run(ClaudeApp.GetRunning)))
        {
            Dialogs.Error(Owner_, $"'{p.Name}' draait nog. Sluit het eerst.");
            return;
        }
        bool canDelete = !Actions.IsDefaultFolder(p) && Directory.Exists(p.FullDataDir);
        if (!Dialogs.ConfirmRemove(Owner_, p, canDelete, out bool deleteData)) return;

        if (await Busy($"'{p.Name}' verwijderen…", () =>
            {
                Actions.Remove(config, p);
                if (deleteData) Actions.DeleteData(p);
            }))
            Flash($"'{p.Name}' verwijderd.");
    }

    void ShowChecks(Row row) =>
        Dialogs.ShowChecks(Owner_, "Controles", [(row.Name, row.Checks)]);

    async Task CheckAllAsync()
    {
        StatusText.Text = "Controleren…";
        await RefreshAsync(findExe: true);
        StatusText.Text = "";
        var groups = rows.Where(r => r.IsSaved).Select(r => (r.Name, r.Checks)).ToList();
        if (groups.Count == 0) { Dialogs.Info(Owner_, "Controles", "Er zijn nog geen profielen."); return; }
        Dialogs.ShowChecks(Owner_, "Alle controles", groups);
    }

    void CreateShortcut(Profile p)
    {
        try
        {
            var path = Actions.CreateDesktopShortcut(p, exe);
            Flash($"Snelkoppeling gemaakt: {Path.GetFileName(path)}");
        }
        catch (Exception ex)
        {
            Dialogs.Error(Owner_, "Snelkoppeling maken mislukt: " + ex.Message, ex);
        }
    }

    static void OpenFolder(string dir)
    {
        if (Directory.Exists(dir)) Process.Start(new ProcessStartInfo("explorer.exe", $"\"{dir}\"") { UseShellExecute = true });
    }

    // ------------------------------------------------------------ event handlers

    static Row RowOf(object sender) => (Row)((FrameworkElement)sender).DataContext;

    async void Action_Click(object sender, RoutedEventArgs e)
    {
        var row = RowOf(sender);
        if (row.Profile is { } p) await OpenAsync(p, closeOthers: false);
        else await SaveRunningAsync(row);
    }

    void Problems_Click(object sender, RoutedEventArgs e) => ShowChecks(RowOf(sender));

    void More_Click(object sender, RoutedEventArgs e)
    {
        var button = (Button)sender;
        var row = RowOf(sender);
        if (row.Profile is not { } p) return;

        var menu = new ContextMenu { PlacementTarget = button, Placement = PlacementMode.Bottom };
        void Item(string header, string glyph, Action click, bool enabled = true)
        {
            var mi = new MenuItem
            {
                Header = header,
                IsEnabled = enabled,
                Icon = new TextBlock { Text = glyph, FontFamily = (FontFamily)FindResource("Icons"), FontSize = 14 },
            };
            mi.Click += (_, _) => click();
            menu.Items.Add(mi);
        }

        Item("Hernoemen…", "", async () => await RenameAsync(p));
        Item("Snelkoppeling op bureaublad", "", () => CreateShortcut(p));
        Item("Controles bekijken", "", () => ShowChecks(row));
        menu.Items.Add(new Separator());
        Item("Verwijderen…", "", async () => await RemoveAsync(p));
        menu.IsOpen = true;
    }

    async void Switch_Click(object sender, RoutedEventArgs e)
    {
        if (RowOf(sender).Profile is { } p) await OpenAsync(p, closeOthers: true);
    }

    async void Stop_Click(object sender, RoutedEventArgs e)
    {
        if (RowOf(sender).Profile is { } p) await CloseProfileAsync(p);
    }

    void Folder_Click(object sender, RoutedEventArgs e) => OpenFolder(RowOf(sender).Dir);

    async void Add_Click(object sender, RoutedEventArgs e) => await AddAsync();

    async void CheckAll_Click(object sender, RoutedEventArgs e) => await CheckAllAsync();

    async void Refresh_Click(object sender, RoutedEventArgs e)
    {
        await RefreshAsync(findExe: true);
        Flash("Bijgewerkt.");
    }

    const string RepoUrl = "https://github.com/ericbruggema/ClaudeProfiles";

    void Info_Click(object sender, RoutedEventArgs e)
    {
        var v = typeof(MainWindow).Assembly.GetName().Version;
        if (Dialogs.Confirm(Owner_, "Over Claude Profiles",
                $"Claude Profiles {v?.ToString(3)}\n\nWerk met meerdere accounts in Claude Desktop.\n\n" +
                $"Claude: {exe ?? "niet gevonden"}\nInstellingen: {ProfileStore.FilePath}\nLogboek: {Log.Folder}\n\n{RepoUrl}",
                "GitHub openen", "Sluiten"))
            Process.Start(new ProcessStartInfo(RepoUrl) { UseShellExecute = true });
    }

    void Log_Click(object sender, RoutedEventArgs e)
    {
        try { Log.Open(); }
        catch (Exception ex) { Dialogs.Error(Owner_, "Logboek openen mislukt: " + ex.Message, ex); }
    }

    /// <summary>The log button turns red once an error was logged during this run.</summary>
    void ShowLogState()
    {
        int n = Log.ErrorCount;
        if (n > 0) LogButton.Foreground = Dialogs.Red;
        LogButton.ToolTip = n == 0
            ? "Logboek openen\nFouten en acties van Claude Profiles."
            : $"Logboek openen\n{n} fout(en) sinds het starten van Claude Profiles.";
    }

    void Autostart_Click(object sender, RoutedEventArgs e)
    {
        try { Autostart.Enabled = AutostartBox.IsChecked == true; }
        catch (Exception ex) { Dialogs.Error(Owner_, "Starten met Windows instellen mislukt: " + ex.Message, ex); }
        ShowAutostart();
    }

    void ShowAutostart()
    {
        bool on = Autostart.Enabled;
        AutostartBox.IsChecked = on;
        AutostartBox.ToolTip = on
            ? "Starten met Windows: aan\nClaude Profiles start verborgen in het systeemvak bij het aanmelden."
            : "Starten met Windows: uit";
    }
}
