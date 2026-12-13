using System.Text.Json;

namespace ClaudeProfiles;

public enum Level { Ok, Warn, Error }

public record CheckResult(Level Level, string Message);

/// <summary>Checks that a profile is usable before Claude is started with it.</summary>
public static class ProfileChecks
{
    public static List<CheckResult> Run(Profile profile, Config config, string? exe)
    {
        var r = new List<CheckResult>();
        void Ok(string m) => r.Add(new(Level.Ok, m));
        void Warn(string m) => r.Add(new(Level.Warn, m));
        void Error(string m) => r.Add(new(Level.Error, m));

        // Claude itself
        if (exe == null) Error("Claude.exe niet gevonden. Stel \"claudeExe\" in, in " + ProfileStore.FilePath);
        else Ok("Claude.exe: " + exe);

        // Name and folder
        if (string.IsNullOrWhiteSpace(profile.Name)) Error("Profiel heeft geen naam.");
        if (!profile.IsDefault && string.IsNullOrWhiteSpace(profile.DataDir)) { Error("Profiel heeft geen gegevensmap."); return r; }

        var dir = profile.FullDataDir;
        var others = config.Profiles.Where(p => p != profile).ToList();
        if (others.Any(p => p.Name.Equals(profile.Name, StringComparison.OrdinalIgnoreCase)))
            Error($"Een ander profiel heet ook '{profile.Name}'.");
        if (others.FirstOrDefault(p => Paths.Same(p.FullDataDir, dir)) is { } dup)
            Error($"Profiel '{dup.Name}' gebruikt dezelfde map. Elk profiel heeft een eigen map nodig.");

        bool isDefault = profile.IsDefault || Paths.Same(dir, ClaudeApp.DefaultDataDir());
        if (profile.IsDefault) Ok("Standaardaccount van Claude; de map volgt Claude ook als een update hem verplaatst.");
        if (!profile.IsDefault && ClaudeApp.MovedTo(dir) is { } moved)
            Error($"Claude heeft de gegevens van deze map verplaatst naar {Paths.Pretty(moved)}. Herstart Claude Profiles om het profiel bij te werken.");
        if (!isDefault && !Paths.IsUnder(dir, Paths.AppData))
            Warn("Map staat niet onder %APPDATA%. Cowork/agent-functies werken daar mogelijk niet.");

        if (!Directory.Exists(dir))
        {
            Warn("Map bestaat nog niet. Hij wordt bij het starten gemaakt; log dan in.");
            return r;
        }
        Ok("Map: " + Paths.Pretty(dir));

        // Login data (heuristic: Electron stores the session in these places)
        bool hasSession = Directory.Exists(Path.Combine(dir, "Local Storage"))
                       || File.Exists(Path.Combine(dir, "Network", "Cookies"))
                       || File.Exists(Path.Combine(dir, "Cookies"));
        if (hasSession) Ok("Inloggegevens aanwezig.");
        else Warn("Nog geen inloggegevens. Log in na het starten.");

        // claude_desktop_config.json (MCP servers, including folders they point to)
        var cfgFile = Path.Combine(dir, "claude_desktop_config.json");
        if (File.Exists(cfgFile)) CheckDesktopConfig(cfgFile, Ok, Warn, Error);

        return r;
    }

    static void CheckDesktopConfig(string file, Action<string> ok, Action<string> warn, Action<string> error)
    {
        JsonDocument doc;
        try { doc = JsonDocument.Parse(File.ReadAllText(file), new JsonDocumentOptions { AllowTrailingCommas = true, CommentHandling = JsonCommentHandling.Skip }); }
        catch (JsonException ex) { error($"claude_desktop_config.json is geen geldige JSON: {ex.Message}"); return; }
        catch (IOException ex) { warn($"claude_desktop_config.json kon niet gelezen worden: {ex.Message}"); return; }

        using (doc)
        {
            if (!doc.RootElement.TryGetProperty("mcpServers", out var servers) || servers.ValueKind != JsonValueKind.Object)
            {
                ok("claude_desktop_config.json is geldig (geen MCP-servers).");
                return;
            }

            int count = 0, problems = 0;
            foreach (var server in servers.EnumerateObject())
            {
                count++;
                if (server.Value.ValueKind != JsonValueKind.Object) continue;
                if (server.Value.TryGetProperty("command", out var cmdEl) && cmdEl.ValueKind == JsonValueKind.String
                    && cmdEl.GetString() is { Length: > 0 } cmd && !CommandExists(cmd))
                {
                    warn($"MCP '{server.Name}': opdracht '{cmd}' niet gevonden.");
                    problems++;
                }

                if (server.Value.TryGetProperty("args", out var args) && args.ValueKind == JsonValueKind.Array)
                {
                    foreach (var a in args.EnumerateArray())
                    {
                        var s = a.ValueKind == JsonValueKind.String ? a.GetString()! : "";
                        if (s.StartsWith('-') || !LooksLikeLocalPath(s)) continue;
                        if (!Directory.Exists(s) && !File.Exists(s))
                        {
                            warn($"MCP '{server.Name}': pad bestaat niet: {s}");
                            problems++;
                        }
                    }
                }
            }
            if (problems == 0) ok($"claude_desktop_config.json is geldig ({count} MCP-server(s), alle opdrachten en paden gevonden).");
        }
    }

    static bool LooksLikeLocalPath(string s) =>
        s.Length >= 3 && char.IsLetter(s[0]) && s[1] == ':' && (s[2] == '\\' || s[2] == '/')
        || s.StartsWith(@"\\");

    static bool CommandExists(string command)
    {
        command = Environment.ExpandEnvironmentVariables(command);
        if (Path.IsPathRooted(command)) return File.Exists(command);

        var exts = Path.HasExtension(command)
            ? new[] { "" }
            : (Environment.GetEnvironmentVariable("PATHEXT") ?? ".EXE;.CMD;.BAT").Split(';').Prepend("").ToArray();
        var dirs = (Environment.GetEnvironmentVariable("PATH") ?? "").Split(Path.PathSeparator, StringSplitOptions.RemoveEmptyEntries);
        return dirs.Any(d => exts.Any(e => File.Exists(Path.Combine(d.Trim('"'), command + e))));
    }
}
