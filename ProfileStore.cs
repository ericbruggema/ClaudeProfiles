using System.Text.Json;
using System.Text.Json.Serialization;

namespace ClaudeProfiles;

public class Profile
{
    public string Name { get; set; } = "";

    /// <summary>Data folder; may contain %ENV% variables (e.g. %APPDATA%\Claude-Work).</summary>
    public string DataDir { get; set; } = "";

    [JsonIgnore]
    public string FullDataDir => Paths.Normalize(Environment.ExpandEnvironmentVariables(DataDir));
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
            return JsonSerializer.Deserialize<Config>(File.ReadAllText(FilePath), Json) ?? new Config();
        }
        catch (JsonException ex)
        {
            throw new InvalidOperationException($"{FilePath} is not valid JSON: {ex.Message}");
        }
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

    /// <summary>Show %APPDATA% instead of the long path, for readability.</summary>
    public static string Pretty(string path) =>
        IsUnder(path, AppData) ? "%APPDATA%" + Normalize(path)[Normalize(AppData).Length..] : path;

    /// <summary>Store paths under %APPDATA% portable (as %APPDATA%\...).</summary>
    public static string ToStored(string path) => Pretty(path);
}
