using System.Diagnostics;
using System.Management;
using System.Text.RegularExpressions;

namespace ClaudeProfiles;

/// <summary>Finds, inspects, starts and stops Claude Desktop instances.</summary>
public static partial class ClaudeApp
{
    public record Instance(int Pid, string ExePath, string DataDir);

    const string MovedMarker = ".user-data-left.";
    static (string Dir, long Ticks)? cachedDefault;
    static string? lastLoggedDefault;

    /// <summary>
    /// The data folder Claude Desktop uses when started normally (no --user-data-dir).
    /// This changes between Claude versions:
    /// <list type="bullet">
    /// <item>regular installer: %APPDATA%\Claude</item>
    /// <item>older Store (MSIX) versions: %LOCALAPPDATA%\Packages\Claude_*\LocalCache\Roaming\Claude</item>
    /// <item>newer Store versions: %LOCALAPPDATA%\Claude-Data\&lt;package&gt;. Claude moves the data there and leaves a
    /// ".user-data-left.&lt;package&gt;" file in the old folder.</item>
    /// </list>
    /// The candidate with the most recently used Claude data wins.
    /// </summary>
    public static string DefaultDataDir()
    {
        var now = Environment.TickCount64;
        if (cachedDefault is { } c && now - c.Ticks < 3000) return c.Dir;

        var best = DefaultCandidates()
            .Where(d => HasUserData(d) && MovedTo(d) == null)
            .Select(d => (dir: d, used: LastUsed(d)))
            .OrderByDescending(x => x.used)
            .Select(x => Paths.Normalize(x.dir))
            .FirstOrDefault();

        // Nothing there yet (fresh install): follow a move marker, otherwise the classic location.
        best ??= DefaultCandidates().Select(MovedTo).FirstOrDefault(m => m != null)
              ?? Paths.Normalize(Path.Combine(Paths.AppData, "Claude"));

        if (lastLoggedDefault == null || !Paths.Same(lastLoggedDefault, best))
        {
            Log.Info((lastLoggedDefault == null ? "Standaardmap van Claude: " : $"Standaardmap van Claude is verplaatst: {Paths.Pretty(lastLoggedDefault)} -> ") + Paths.Pretty(best));
            lastLoggedDefault = best;
        }
        cachedDefault = (best, now);
        return best;
    }

    /// <summary>All places where Claude keeps (or kept) the data of its default account.</summary>
    static IEnumerable<string> DefaultCandidates()
    {
        yield return Path.Combine(Paths.AppData, "Claude");

        var moved = Path.Combine(Paths.LocalAppData, "Claude-Data");
        if (Directory.Exists(moved))
            foreach (var d in SafeDirs(moved, "*")) yield return d;

        var packages = Path.Combine(Paths.LocalAppData, "Packages");
        if (Directory.Exists(packages))
            foreach (var pkg in SafeDirs(packages, "*Claude*"))
                yield return Path.Combine(pkg, "LocalCache", "Roaming", "Claude");
    }

    static string[] SafeDirs(string dir, string pattern)
    {
        try { return Directory.GetDirectories(dir, pattern); }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException) { return []; }
    }

    /// <summary>True for any folder Claude uses or used for its default account, also after it moved.</summary>
    public static bool IsDefaultLocation(string dir) =>
        Paths.Same(dir, DefaultDataDir()) || DefaultCandidates().Any(c => Paths.Same(c, dir));

    /// <summary>When Claude moved the data out of this folder, the new folder; otherwise null.</summary>
    public static string? MovedTo(string dir)
    {
        try
        {
            if (!Directory.Exists(dir)) return null;
            foreach (var marker in Directory.EnumerateFiles(dir, MovedMarker + "*"))
            {
                var id = Path.GetFileName(marker)[MovedMarker.Length..];
                var target = Path.Combine(Paths.LocalAppData, "Claude-Data", id);
                if (id.Length > 0 && Directory.Exists(target)) return Paths.Normalize(target);
            }
        }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException) { }
        return null;
    }

    static bool HasUserData(string dir) =>
        File.Exists(Path.Combine(dir, "Local State"))
        || Directory.Exists(Path.Combine(dir, "Local Storage"))
        || File.Exists(Path.Combine(dir, "config.json"));

    static DateTime LastUsed(string dir) =>
        new[] { "Local State", "Preferences", "config.json" }
            .Select(f => Path.Combine(dir, f))
            .Where(File.Exists)
            .Select(File.GetLastWriteTimeUtc)
            .DefaultIfEmpty(Directory.GetLastWriteTimeUtc(dir))
            .Max();

    public static string? FindExe(string? configured)
    {
        if (!string.IsNullOrWhiteSpace(configured))
        {
            var p = Environment.ExpandEnvironmentVariables(configured);
            if (File.Exists(p)) return p;
            // The configured path may point into an old version folder (Store installs put the version in the path).
        }

        // 1. Take it from a running instance.
        var running = GetRunning().Select(i => i.ExePath).FirstOrDefault(p => p.Length > 0);
        if (running != null) return running;

        // 2. Regular installer (Squirrel): %LOCALAPPDATA%\AnthropicClaude\app-x.y.z\claude.exe
        var squirrel = Path.Combine(Paths.LocalAppData, "AnthropicClaude");
        if (Directory.Exists(squirrel))
        {
            var newest = Directory.GetDirectories(squirrel, "app-*")
                .Select(d => (dir: d, ver: Version.TryParse(Path.GetFileName(d)[4..], out var v) ? v : new Version(0, 0)))
                .OrderByDescending(x => x.ver)
                .Select(x => Path.Combine(x.dir, "claude.exe"))
                .FirstOrDefault(File.Exists);
            if (newest != null) return newest;

            var stub = Path.Combine(squirrel, "claude.exe");
            if (File.Exists(stub)) return stub;
        }

        // 3. Microsoft Store / MSIX: start the exe inside the package directly.
        var location = RunPowerShell("(Get-AppxPackage -Name '*Claude*' | Select-Object -First 1).InstallLocation")?.Trim();
        if (!string.IsNullOrEmpty(location))
        {
            var p = Path.Combine(location, "app", "Claude.exe");
            if (File.Exists(p)) return p;
        }
        return null;
    }

    /// <summary>All running Claude Desktop main processes, with the data folder each one uses.</summary>
    public static List<Instance> GetRunning()
    {
        var result = new List<Instance>();
        using var searcher = new ManagementObjectSearcher(
            "SELECT ProcessId, ExecutablePath, CommandLine FROM Win32_Process WHERE Name = 'claude.exe'");

        foreach (ManagementObject mo in searcher.Get())
        {
            var cmd = mo["CommandLine"] as string ?? "";
            var exe = mo["ExecutablePath"] as string ?? "";

            if (cmd.Contains("--type=")) continue;   // Electron child process (renderer, gpu, ...)
            if (!IsDesktopExe(exe)) continue;        // e.g. the Claude Code CLI, which is also claude.exe

            var dir = ParseDataDir(cmd) ?? DefaultDataDir();
            result.Add(new Instance(Convert.ToInt32(mo["ProcessId"]), exe, Paths.Normalize(dir)));
        }
        return result;
    }

    static bool IsDesktopExe(string exe)
    {
        if (exe.Length == 0) return true; // no access to path; assume desktop
        if (exe.Contains(@"\AnthropicClaude\", StringComparison.OrdinalIgnoreCase)) return true;
        if (exe.Contains(@"\WindowsApps\", StringComparison.OrdinalIgnoreCase)) return true;
        var dir = Path.GetDirectoryName(exe)!;
        return File.Exists(Path.Combine(dir, "resources", "app.asar")); // Electron app layout
    }

    [GeneratedRegex("""--user-data-dir[= ](?:"([^"]+)"|(\S+))""", RegexOptions.IgnoreCase)]
    private static partial Regex DataDirArg();

    static string? ParseDataDir(string commandLine)
    {
        var m = DataDirArg().Match(commandLine);
        if (!m.Success) return null;
        return (m.Groups[1].Success ? m.Groups[1].Value : m.Groups[2].Value).Trim('"');
    }

    /// <summary>
    /// Starts Claude for this data folder, or with Claude's own default folder when dataDir is null.
    /// If it is already running, Claude just brings that window to the front.
    /// </summary>
    public static void Start(string exe, string? dataDir)
    {
        if (dataDir != null) Directory.CreateDirectory(dataDir);
        var psi = new ProcessStartInfo(exe)
        {
            UseShellExecute = false,
            WorkingDirectory = Path.GetDirectoryName(exe)!,
        };
        if (dataDir != null) psi.ArgumentList.Add($"--user-data-dir={dataDir}");
        Process.Start(psi);
    }

    /// <summary>Closes an instance: first politely, then forcefully after a few seconds.</summary>
    public static void Stop(Instance instance)
    {
        try
        {
            using var p = Process.GetProcessById(instance.Pid);
            p.CloseMainWindow();
            if (!p.WaitForExit(5000))
            {
                Log.Warn($"Claude (pid {instance.Pid}) sloot niet binnen 5 seconden; wordt geforceerd gestopt.");
                p.Kill(entireProcessTree: true);
            }
            p.WaitForExit(5000);
        }
        catch (ArgumentException) { /* already gone */ }
        catch (InvalidOperationException) { /* already gone */ }
    }

    static string? RunPowerShell(string command)
    {
        try
        {
            var psi = new ProcessStartInfo("powershell.exe")
            {
                RedirectStandardOutput = true,
                UseShellExecute = false,
                CreateNoWindow = true,
            };
            foreach (var a in new[] { "-NoProfile", "-NonInteractive", "-Command", command }) psi.ArgumentList.Add(a);
            using var p = Process.Start(psi)!;
            var output = p.StandardOutput.ReadToEnd();
            p.WaitForExit(15000);
            return output;
        }
        catch (Exception ex)
        {
            Log.Warn("PowerShell uitvoeren mislukt (zoeken naar de Store-versie van Claude).", ex);
            return null;
        }
    }
}
