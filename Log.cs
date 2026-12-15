using System.Diagnostics;
using System.Text;

namespace ClaudeProfiles;

/// <summary>
/// Simple log file, one per day: %APPDATA%\ClaudeProfiles\logs\ClaudeProfiles-yyyy-MM-dd.log.
/// Logging never throws; files older than <see cref="KeepDays"/> days are removed.
/// </summary>
public static class Log
{
    const int KeepDays = 14;
    static readonly object Gate = new();
    static bool cleaned;

    public static string Folder => Path.Combine(Paths.AppData, "ClaudeProfiles", "logs");
    public static string TodayFile => Path.Combine(Folder, $"ClaudeProfiles-{DateTime.Now:yyyy-MM-dd}.log");

    /// <summary>Number of errors written since this program started.</summary>
    public static int ErrorCount { get; private set; }

    /// <summary>Raised (on any thread) after an error was written.</summary>
    public static event Action? ErrorLogged;

    public static void Info(string message) => Write("INFO ", message, null);
    public static void Warn(string message, Exception? ex = null) => Write("WARN ", message, ex);

    /// <summary>Problems the user caused or can fix (<see cref="UserError"/>) are warnings without a stack trace; the rest are errors.</summary>
    public static void Problem(string message, Exception? ex)
    {
        if (ex is UserError) Warn(message);
        else Error(message, ex);
    }

    public static void Error(string message, Exception? ex = null)
    {
        Write("ERROR", message, ex);
        ErrorCount++;
        try { ErrorLogged?.Invoke(); } catch { }
    }

    static void Write(string level, string message, Exception? ex)
    {
        try
        {
            var sb = new StringBuilder();
            sb.Append($"{DateTime.Now:yyyy-MM-dd HH:mm:ss.fff} [{level}] [{Environment.ProcessId}] {message}");
            if (ex != null)
            {
                sb.AppendLine();
                sb.Append("    " + ex.ToString().Replace("\n", "\n    "));
            }
            sb.AppendLine();

            lock (Gate)
            {
                Directory.CreateDirectory(Folder);
                // Several processes may write (window + command line); retry briefly when the file is busy.
                for (int i = 0; ; i++)
                {
                    try { File.AppendAllText(TodayFile, sb.ToString(), Encoding.UTF8); break; }
                    catch (IOException) when (i < 5) { Thread.Sleep(20); }
                }
                if (!cleaned) { cleaned = true; Cleanup(); }
            }
        }
        catch
        {
            // Never let logging break the program.
        }
    }

    static void Cleanup()
    {
        foreach (var f in Directory.GetFiles(Folder, "ClaudeProfiles-*.log"))
            if (File.GetLastWriteTime(f) < DateTime.Now.AddDays(-KeepDays))
                try { File.Delete(f); } catch { }
    }

    /// <summary>Logs crashes that nothing else catches.</summary>
    public static void InstallCrashHandlers()
    {
        AppDomain.CurrentDomain.UnhandledException += (_, e) =>
            Error("Onverwachte fout; het programma stopt.", e.ExceptionObject as Exception);
        TaskScheduler.UnobservedTaskException += (_, e) =>
        {
            Error("Onverwachte fout in achtergrondtaak.", e.Exception);
            e.SetObserved();
        };
    }

    /// <summary>First lines of a run: version and environment, handy when reading a log someone sends.</summary>
    public static void Startup(string mode)
    {
        var v = typeof(Log).Assembly.GetName().Version?.ToString(3);
        Info($"---- Claude Profiles {v} gestart ({mode}) · Windows {Environment.OSVersion.Version} · {Environment.ProcessPath}");
    }

    /// <summary>Opens today's log in the default editor, or the log folder when there is no log yet.</summary>
    public static void Open()
    {
        Directory.CreateDirectory(Folder);
        var target = File.Exists(TodayFile) ? TodayFile
            : Directory.GetFiles(Folder, "ClaudeProfiles-*.log").OrderByDescending(f => f).FirstOrDefault();
        Process.Start(target != null
            ? new ProcessStartInfo(target) { UseShellExecute = true }
            : new ProcessStartInfo("explorer.exe", $"\"{Folder}\"") { UseShellExecute = true });
    }
}
