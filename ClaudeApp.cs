using System.Diagnostics;
using System.Management;
using System.Text.RegularExpressions;

namespace ClaudeProfiles;

/// <summary>Finds, inspects, starts and stops Claude Desktop instances.</summary>
public static partial class ClaudeApp
{
    public record Instance(int Pid, string ExePath, string DataDir);

    /// <summary>The data folder Claude Desktop uses when started normally (no --user-data-dir).</summary>
    public static string DefaultDataDir()
    {
        var normal = Path.Combine(Paths.AppData, "Claude");
        if (Directory.Exists(normal)) return Paths.Normalize(normal);

        // Store/MSIX installs may redirect %APPDATA% into the package folder.
        var packages = Path.Combine(Paths.LocalAppData, "Packages");
        if (Directory.Exists(packages))
        {
            foreach (var pkg in Directory.GetDirectories(packages, "*Claude*"))
            {
                var redirected = Path.Combine(pkg, "LocalCache", "Roaming", "Claude");
                if (Directory.Exists(redirected)) return Paths.Normalize(redirected);
            }
        }
        return Paths.Normalize(normal);
    }

    public static string? FindExe(string? configured)
    {
        if (!string.IsNullOrWhiteSpace(configured))
        {
            var p = Environment.ExpandEnvironmentVariables(configured);
            return File.Exists(p) ? p : null;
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

    /// <summary>Starts Claude for this data folder. If it is already running, Claude just brings that window to the front.</summary>
    public static void Start(string exe, string dataDir)
    {
        Directory.CreateDirectory(dataDir);
        var psi = new ProcessStartInfo(exe)
        {
            UseShellExecute = false,
            WorkingDirectory = Path.GetDirectoryName(exe)!,
        };
        psi.ArgumentList.Add($"--user-data-dir={dataDir}");
        Process.Start(psi);
    }

    /// <summary>Closes an instance: first politely, then forcefully after a few seconds.</summary>
    public static void Stop(Instance instance)
    {
        try
        {
            using var p = Process.GetProcessById(instance.Pid);
            p.CloseMainWindow();
            if (!p.WaitForExit(5000)) p.Kill(entireProcessTree: true);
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
        catch { return null; }
    }
}
