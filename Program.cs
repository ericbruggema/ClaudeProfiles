using System.Runtime.Versioning;
using System.Windows;

[assembly: SupportedOSPlatform("windows")]

namespace ClaudeProfiles;

public static class Program
{
    const string MutexName = @"Local\ClaudeProfiles.Gui";
    const string ShowEventName = @"Local\ClaudeProfiles.Show";

    [STAThread]
    public static int Main(string[] args)
    {
        bool startHidden = args.Any(a => a.Equals("--tray", StringComparison.OrdinalIgnoreCase));
        var rest = args.Where(a => !a.Equals("--tray", StringComparison.OrdinalIgnoreCase)).ToArray();
        Log.InstallCrashHandlers();
        if (rest.Length > 0) return Cli.Run(rest);

        // One window at a time: a second start just brings the first one to the front.
        using var mutex = new Mutex(true, MutexName, out bool first);
        if (!first)
        {
            try { using var ev = EventWaitHandle.OpenExisting(ShowEventName); ev.Set(); } catch { }
            return 0;
        }
        using var showEvent = new EventWaitHandle(false, EventResetMode.AutoReset, ShowEventName);

        var app = CreateApp();
        Log.Startup(startHidden ? "systeemvak" : "venster");

        Config config;
        try { config = ProfileStore.Load(); }
        catch (Exception ex) when (ex is InvalidOperationException or IOException)
        {
            Dialogs.Error(null, ex.Message, ex);
            return 1;
        }
        if (!ProfileStore.Exists) FirstRun(config);

        var window = new MainWindow(config);
        using var tray = new Tray(window, config);
        app.SessionEnding += (_, _) => window.ExitRequested = true; // don't block Windows sign-out

        ThreadPool.RegisterWaitForSingleObject(showEvent,
            (_, _) => app.Dispatcher.BeginInvoke(window.ShowAndActivate), null, Timeout.Infinite, executeOnlyOnce: false);

        if (!startHidden) window.Show();
        int code = app.Run();
        Log.Info("Afgesloten.");
        return code;
    }

    /// <summary>WPF application with the Fluent theme, following Windows light/dark mode.</summary>
    public static Application CreateApp()
    {
        if (Application.Current is { } current) return current;
        var app = new Application
        {
            ThemeMode = ThemeMode.System,
            ShutdownMode = ShutdownMode.OnExplicitShutdown,
        };
        // An unexpected error in the window: log it, tell the user, and keep running.
        app.DispatcherUnhandledException += (_, e) =>
        {
            e.Handled = true;
            Dialogs.Error(null, "Er ging iets onverwachts mis: " + e.Exception.Message +
                "\n\nDe details staan in het logboek.", e.Exception);
        };
        return app;
    }

    /// <summary>First start: save the account Claude currently uses as the first profile.</summary>
    static void FirstRun(Config config)
    {
        var name = Dialogs.Prompt(null, "Welkom bij Claude Profiles",
            "Eerst sla ik het account op dat Claude nu gebruikt.\nHoe wil je dit account noemen? (bijvoorbeeld je e-mailadres)",
            "Standaard", ok: "Opslaan") ?? "Standaard";
        if (name.Contains('"')) name = name.Replace("\"", "");
        config.Profiles.Add(new Profile { Name = name, IsDefault = true });
        ProfileStore.Save(config);
        Log.Info($"Eerste start: standaardaccount opgeslagen als '{name}'.");
    }
}
