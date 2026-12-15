namespace ClaudeProfiles;

/// <summary>A problem to show to the user as-is.</summary>
public class UserError(string message) : Exception(message);

/// <summary>Profile operations shared by the window, the tray icon and the command line.</summary>
public static class Actions
{
    public static bool IsRunning(Profile p, IEnumerable<ClaudeApp.Instance> running) =>
        running.Any(r => Paths.Same(r.DataDir, p.FullDataDir));

    public static string CleanName(Config config, string? name, Profile? self = null)
    {
        name = name?.Trim() ?? "";
        if (name.Length == 0) throw new UserError("Geef een naam op.");
        if (name.Contains('"')) throw new UserError("Een naam mag geen aanhalingstekens (\") bevatten.");
        if (config.Profiles.Any(p => p != self && p.Name.Equals(name, StringComparison.OrdinalIgnoreCase)))
            throw new UserError($"Er is al een profiel met de naam '{name}'.");
        return name;
    }

    /// <summary>New empty profile in %APPDATA%\Claude-&lt;name&gt;. Sign in when Claude first opens with it.</summary>
    public static Profile Add(Config config, string name)
    {
        name = CleanName(config, name);
        var safe = string.Concat(name.Select(c => Path.GetInvalidFileNameChars().Contains(c) || c == ' ' ? '-' : c));
        var dir = Path.Combine(Paths.AppData, "Claude-" + safe);
        if (config.FindByDir(dir) is { } other)
            throw new UserError($"De map {Paths.Pretty(dir)} wordt al gebruikt door '{other.Name}'.");

        Directory.CreateDirectory(dir);
        var profile = new Profile { Name = name, DataDir = Paths.ToStored(dir) };
        config.Profiles.Add(profile);
        ProfileStore.Save(config);
        Log.Info($"Profiel '{name}' toegevoegd: {Paths.Pretty(dir)}");
        return profile;
    }

    /// <summary>Save an existing data folder (e.g. the default one, or a running unsaved instance) as a profile.</summary>
    public static Profile SaveFolder(Config config, string name, string dir)
    {
        if (config.FindByDir(dir) is { } existing)
            throw new UserError($"Deze map is al opgeslagen als '{existing.Name}'.");
        name = CleanName(config, name);
        if (!Directory.Exists(dir))
            throw new UserError($"Geen Claude-gegevens gevonden in {Paths.Pretty(dir)}. Start Claude en log eerst in.");

        // Claude's own default folder is stored as "default", so it keeps working when Claude moves it.
        var profile = ClaudeApp.IsDefaultLocation(dir) && !config.Profiles.Any(p => p.IsDefault)
            ? new Profile { Name = name, IsDefault = true }
            : new Profile { Name = name, DataDir = Paths.ToStored(dir) };
        config.Profiles.Add(profile);
        ProfileStore.Save(config);
        Log.Info($"Profiel '{name}' opgeslagen: {(profile.IsDefault ? "standaardaccount" : Paths.Pretty(dir))}");
        return profile;
    }

    public static void Rename(Config config, Profile profile, string newName)
    {
        var old = profile.Name;
        profile.Name = CleanName(config, newName, profile);
        ProfileStore.Save(config);
        Log.Info($"Profiel '{old}' hernoemd naar '{profile.Name}'.");
    }

    public static bool IsDefaultFolder(Profile p) => p.IsDefault || ClaudeApp.IsDefaultLocation(p.FullDataDir);

    /// <summary>Removes the profile from the list. The data folder stays; see <see cref="DeleteData"/>.</summary>
    public static void Remove(Config config, Profile profile)
    {
        if (IsRunning(profile, ClaudeApp.GetRunning()))
            throw new UserError($"'{profile.Name}' draait nog. Sluit het eerst.");
        config.Profiles.Remove(profile);
        ProfileStore.Save(config);
        Log.Info($"Profiel '{profile.Name}' verwijderd.");
    }

    public static void DeleteData(Profile profile)
    {
        if (IsDefaultFolder(profile)) throw new UserError("De standaardmap van Claude wordt nooit verwijderd.");
        if (!Directory.Exists(profile.FullDataDir)) return;
        Directory.Delete(profile.FullDataDir, recursive: true);
        Log.Info($"Gegevensmap van '{profile.Name}' verwijderd: {Paths.Pretty(profile.FullDataDir)}");
    }

    /// <summary>Starts (or focuses) the profile. With closeOthers, all other Claude instances are closed first.</summary>
    public static void Launch(string exe, Profile profile, bool closeOthers)
    {
        if (closeOthers)
            foreach (var r in ClaudeApp.GetRunning().Where(r => !Paths.Same(r.DataDir, profile.FullDataDir)))
            {
                Log.Info($"Wisselen: Claude sluiten (pid {r.Pid}, {Paths.Pretty(r.DataDir)}).");
                ClaudeApp.Stop(r);
            }
        Log.Info($"Starten: '{profile.Name}' ({(profile.IsDefault ? "standaardaccount, " : "")}{Paths.Pretty(profile.FullDataDir)}) met {exe}");
        // The default profile starts without --user-data-dir, so Claude itself picks (and may move) its folder.
        ClaudeApp.Start(exe, profile.IsDefault ? null : profile.FullDataDir);
    }

    /// <returns>false when the profile was not running.</returns>
    public static bool Close(Profile profile)
    {
        var instances = ClaudeApp.GetRunning().Where(r => Paths.Same(r.DataDir, profile.FullDataDir)).ToList();
        instances.ForEach(ClaudeApp.Stop);
        if (instances.Count > 0) Log.Info($"'{profile.Name}' gesloten.");
        return instances.Count > 0;
    }

    /// <summary>Desktop shortcut that opens Claude with this profile (via this program, so the checks still run).</summary>
    public static string CreateDesktopShortcut(Profile profile, string? claudeExe)
    {
        var safe = string.Concat(profile.Name.Select(c => Path.GetInvalidFileNameChars().Contains(c) ? '-' : c));
        var path = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory), $"Claude - {safe}.lnk");
        var self = Environment.ProcessPath ?? throw new UserError("Kan het pad van dit programma niet bepalen.");

        var type = Type.GetTypeFromProgID("WScript.Shell") ?? throw new UserError("Windows Script Host is niet beschikbaar.");
        dynamic shell = Activator.CreateInstance(type)!;
        dynamic link = shell.CreateShortcut(path);
        link.TargetPath = self;
        link.Arguments = $"open \"{profile.Name}\"";
        link.WorkingDirectory = Path.GetDirectoryName(self);
        link.Description = $"Claude openen met profiel {profile.Name}";
        link.IconLocation = (claudeExe ?? self) + ",0";
        link.Save();
        Log.Info($"Snelkoppeling gemaakt voor '{profile.Name}': {path}");
        return path;
    }
}

/// <summary>"Start with Windows" via the HKCU Run key.</summary>
public static class Autostart
{
    const string Key = @"Software\Microsoft\Windows\CurrentVersion\Run";
    const string Name = "ClaudeProfiles";

    public static bool Enabled
    {
        get
        {
            using var k = Microsoft.Win32.Registry.CurrentUser.OpenSubKey(Key);
            return k?.GetValue(Name) is string;
        }
        set
        {
            using var k = Microsoft.Win32.Registry.CurrentUser.CreateSubKey(Key);
            if (value) k.SetValue(Name, $"\"{Environment.ProcessPath}\" --tray");
            else k.DeleteValue(Name, throwOnMissingValue: false);
            Log.Info("Starten met Windows: " + (value ? "aan" : "uit"));
        }
    }
}
