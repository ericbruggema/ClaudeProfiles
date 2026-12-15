using System.Text.Json;
using System.Text.Json.Serialization;

namespace ClaudeProfiles;

public class Profile
{
    public string Name { get; set; } = "";

    /// <summary>
    /// The account Claude uses when it is started normally. No folder is stored for it:
    /// Claude decides where that data lives, and newer versions move it (see <see cref="ClaudeApp.DefaultDataDir"/>).
    /// </summary>
    public bool IsDefault { get; set; }

    /// <summary>Data folder; may contain %ENV% variables (e.g. %APPDATA%\Claude-Work). Empty for the default profile.</summary>
    public string DataDir { get; set; } = "";

    [JsonIgnore]
    public string FullDataDir => IsDefault
        ? ClaudeApp.DefaultDataDir()
        : Paths.Normalize(Environment.ExpandEnvironmentVariables(DataDir));
}

public class Config
{
    /// <summary>Optional: full path to Claude.exe. Leave null to auto-detect.</summary>
    public string? ClaudeExe { get; set; }

    public List<Profile> Profiles { get; set; } = new();

    public Profile? Find(string name) =>
        Profiles.FirstOrDefault(p => p.Name.Equals(name, StringComparison.OrdinalIgnoreCase));

    public Profile? FindByDir(string dir) =>
        Profiles.FirstOrDefault(p => Paths.Same(p.FullDataDir, dir));
}

public static class ProfileStore
{
    static readonly JsonSerializerOptions Json = new() { WriteIndented = true, PropertyNamingPolicy = JsonNamingPolicy.CamelCase };

    public static string FilePath => Path.Combine(Paths.AppData, "ClaudeProfiles", "profiles.json");

    public static bool Exists => File.Exists(FilePath);

    public static Config Load()
    {
        if (!Exists) return new Config();
        try
        {
            var config = JsonSerializer.Deserialize<Config>(File.ReadAllText(FilePath), Json) ?? new Config();
            if (Migrate(config)) Save(config);
            return config;
        }
        catch (JsonException ex)
        {
            throw new InvalidOperationException($"{FilePath} is geen geldige JSON: {ex.Message}", ex);
        }
    }

    /// <summary>
    /// Repairs profiles after Claude moved its data. Older versions of this program stored the default
    /// account as a fixed folder (e.g. %APPDATA%\Claude or the Store package folder); Claude updates can move
    /// that data, after which the folder no longer matched. Such profiles become "default" profiles.
    /// </summary>
    /// <returns>true when something changed.</returns>
    static bool Migrate(Config config)
    {
        bool changed = false;
        foreach (var p in config.Profiles.Where(p => !p.IsDefault && p.DataDir.Length > 0))
        {
            string dir;
            try { dir = p.FullDataDir; } catch (Exception ex) when (ex is ArgumentException or NotSupportedException or PathTooLongException) { continue; }

            if (ClaudeApp.IsDefaultLocation(dir) && !config.Profiles.Any(o => o.IsDefault))
            {
                Log.Info($"Profiel '{p.Name}' omgezet naar standaardaccount (was {p.DataDir}).");
                p.IsDefault = true;
                p.DataDir = "";
                changed = true;
            }
            else if (ClaudeApp.MovedTo(dir) is { } moved)
            {
                Log.Info($"Profiel '{p.Name}': Claude heeft de map verplaatst, {p.DataDir} -> {Paths.ToStored(moved)}.");
                p.DataDir = Paths.ToStored(moved);
                changed = true;
            }
        }
        return changed;
    }

    public static void Save(Config config)
    {
        Directory.CreateDirectory(Path.GetDirectoryName(FilePath)!);
        File.WriteAllText(FilePath, JsonSerializer.Serialize(config, Json));
    }
}

public static class Paths
{
    public static string AppData => Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData);
    public static string LocalAppData => Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);

    public static string Normalize(string path) =>
        Path.GetFullPath(path).TrimEnd(Path.DirectorySeparatorChar, Path.AltDirectorySeparatorChar);

    public static bool Same(string a, string b) =>
        string.Equals(Normalize(a), Normalize(b), StringComparison.OrdinalIgnoreCase);

    public static bool IsUnder(string path, string root) =>
        Normalize(path).StartsWith(Normalize(root) + Path.DirectorySeparatorChar, StringComparison.OrdinalIgnoreCase);

    /// <summary>Show %APPDATA% / %LOCALAPPDATA% instead of the long path, for readability.</summary>
    public static string Pretty(string path) =>
        IsUnder(path, AppData) ? "%APPDATA%" + Normalize(path)[Normalize(AppData).Length..]
        : IsUnder(path, LocalAppData) ? "%LOCALAPPDATA%" + Normalize(path)[Normalize(LocalAppData).Length..]
        : path;

    /// <summary>Store paths under %APPDATA% portable (as %APPDATA%\...).</summary>
    public static string ToStored(string path) => Pretty(path);
}
