using System.Runtime.InteropServices;
using System.Text;

namespace ClaudeProfiles;

/// <summary>
/// Command line, used by desktop shortcuts and scripts. No main window opens.
/// Output goes to the console it was started from; without a console, problems appear in a dialog.
/// </summary>
static partial class Cli
{
    [LibraryImport("kernel32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool AttachConsole(int processId);

    static bool hasConsole;

    public static int Run(string[] a)
    {
        hasConsole = AttachConsole(-1);
        if (hasConsole)
        {
            Console.OutputEncoding = Encoding.UTF8;
            Console.WriteLine();
        }

        Log.Startup("opdracht: " + string.Join(' ', a));
        try
        {
            var config = ProfileStore.Load();
            if (!ProfileStore.Exists)
            {
                config.Profiles.Add(new Profile { Name = "Standaard", IsDefault = true });
                ProfileStore.Save(config);
            }

            string cmd = a[0].ToLowerInvariant();
            string? name = a.Skip(1).FirstOrDefault(x => !x.StartsWith("--"));
            bool force = a.Contains("--force", StringComparer.OrdinalIgnoreCase);
            Profile Need() => name == null
                ? throw new UserError("Geef een profielnaam op.")
                : config.Find(name) ?? throw new UserError($"Geen profiel met de naam '{name}'. Bestaande profielen: {string.Join(", ", config.Profiles.Select(p => p.Name))}");

            switch (cmd)
            {
                case "list": List(config); return 0;
                case "log":
                    Out(Log.TodayFile);
                    Log.Open();
                    return 0;
                case "check": return CheckAll(config) ? 0 : 2;
                case "open": return Open(config, Need(), closeOthers: false, force);
                case "switch": return Open(config, Need(), closeOthers: true, force);
                case "close":
                    var c = Need();
                    Out(Actions.Close(c) ? $"'{c.Name}' gesloten." : $"'{c.Name}' draaide niet.");
                    return 0;
                case "add":
                    var added = Actions.Add(config, name ?? throw new UserError("Geef een naam op."));
                    Out($"'{added.Name}' toegevoegd: {Paths.Pretty(added.FullDataDir)}. Log in als Claude ermee opent.");
                    return 0;
                case "save":
                    var saved = Actions.SaveFolder(config, name ?? "Standaard", ClaudeApp.DefaultDataDir());
                    Out($"Huidig account opgeslagen als '{saved.Name}'.");
                    return 0;
                case "remove":
                    var r = Need();
                    Actions.Remove(config, r);
                    if (a.Contains("--delete-data", StringComparer.OrdinalIgnoreCase)) Actions.DeleteData(r);
                    Out($"'{r.Name}' verwijderd.");
                    return 0;
                default:
                    Usage();
                    return 1;
            }
        }
        catch (Exception ex) when (ex is UserError or InvalidOperationException or IOException or UnauthorizedAccessException or System.ComponentModel.Win32Exception)
        {
            Fail(ex.Message, ex);
            return 1;
        }
    }

    static int Open(Config config, Profile p, bool closeOthers, bool force)
    {
        var exe = ClaudeApp.FindExe(config.ClaudeExe) ?? throw new UserError("Claude.exe niet gevonden. Stel \"claudeExe\" in, in " + ProfileStore.FilePath);
        var results = ProfileChecks.Run(p, config, exe);
        if (hasConsole) Print(results);

        var errors = results.Where(r => r.Level == Level.Error).ToList();
        if (errors.Count > 0 && !force)
        {
            if (hasConsole) { Console.Error.WriteLine("Problemen gevonden. Gebruik --force om toch te starten."); return 2; }
            Program.CreateApp();
            if (!Dialogs.Confirm(null, "Problemen gevonden",
                    $"'{p.Name}' heeft problemen:\n\n" + string.Join("\n", errors.Select(e => "✘ " + e.Message)) + "\n\nToch starten?",
                    "Toch starten", "Annuleren"))
                return 2;
        }

        Actions.Launch(exe, p, closeOthers);
        Out($"'{p.Name}' gestart.");
        return 0;
    }

    static void List(Config config)
    {
        var running = ClaudeApp.GetRunning();
        foreach (var p in config.Profiles)
            Out($"{(Actions.IsRunning(p, running) ? "● draait  " : "○ gesloten")}  {p.Name,-24} {Paths.Pretty(p.FullDataDir)}");
        foreach (var r in running.Where(r => config.FindByDir(r.DataDir) == null))
            Out($"● draait    {"(niet opgeslagen)",-24} {Paths.Pretty(r.DataDir)}");
    }

    static bool CheckAll(Config config)
    {
        var exe = ClaudeApp.FindExe(config.ClaudeExe);
        bool ok = true;
        foreach (var p in config.Profiles)
        {
            var results = ProfileChecks.Run(p, config, exe);
            Out($"[{p.Name}]");
            Print(results);
            ok &= results.All(r => r.Level != Level.Error);
        }
        if (!hasConsole)
        {
            Program.CreateApp();
            Dialogs.ShowChecks(null, "Alle controles", config.Profiles.Select(p => (p.Name, ProfileChecks.Run(p, config, exe))));
        }
        return ok;
    }

    static void Print(List<CheckResult> results)
    {
        foreach (var r in results) Out($"  {Dialogs.GlyphFor(r.Level)} {r.Message}");
    }

    static void Out(string line)
    {
        if (hasConsole) Console.WriteLine(line);
    }

    static void Fail(string message, Exception? ex = null)
    {
        if (hasConsole) { Log.Problem(message, ex); Console.Error.WriteLine(message); return; }
        Program.CreateApp();
        Dialogs.Error(null, message, ex);
    }

    static void Usage()
    {
        const string text = """
            Zonder argumenten opent het venster. Opdrachten:
              ClaudeProfiles open   <naam> [--force]   profiel starten of naar voren halen
              ClaudeProfiles switch <naam> [--force]   andere profielen sluiten, dan dit openen
              ClaudeProfiles close  <naam>
              ClaudeProfiles list
              ClaudeProfiles check
              ClaudeProfiles add    <naam>             nieuw leeg profiel (inloggen bij eerste start)
              ClaudeProfiles save   <naam>             huidig standaardaccount opslaan
              ClaudeProfiles remove <naam> [--delete-data]
              ClaudeProfiles log                       logboek openen (fouten en acties)
              ClaudeProfiles --tray                    verborgen starten in het systeemvak
            """;
        if (hasConsole) Console.WriteLine(text);
        else { Program.CreateApp(); Dialogs.Info(null, "Claude Profiles", text); }
    }
}
