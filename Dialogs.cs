using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;

namespace ClaudeProfiles;

/// <summary>Small Fluent-styled dialogs, built in code.</summary>
public static class Dialogs
{
    public static readonly Brush Green = Frozen(0x2E, 0xA0, 0x43);
    public static readonly Brush Orange = Frozen(0xD2, 0x99, 0x22);
    public static readonly Brush Red = Frozen(0xE5, 0x53, 0x4B);
    public static readonly Brush Gray = Frozen(0x8A, 0x8A, 0x8A);

    static Brush Frozen(byte r, byte g, byte b) { var x = new SolidColorBrush(Color.FromRgb(r, g, b)); x.Freeze(); return x; }

    public static Brush BrushFor(Level l) => l switch { Level.Ok => Green, Level.Warn => Orange, _ => Red };
    public static string GlyphFor(Level l) => l switch { Level.Ok => "✔", Level.Warn => "!", _ => "✘" };

    sealed class Shell
    {
        public readonly Window Window;
        public readonly StackPanel Body = new();
        readonly StackPanel buttons = new() { Orientation = Orientation.Horizontal, HorizontalAlignment = HorizontalAlignment.Right, Margin = new Thickness(0, 20, 0, 0) };

        public Shell(Window? owner, string title, double width = 420)
        {
            Window = new Window
            {
                Title = title,
                Width = width,
                SizeToContent = SizeToContent.Height,
                ResizeMode = ResizeMode.NoResize,
                ShowInTaskbar = owner == null,
                WindowStartupLocation = owner != null ? WindowStartupLocation.CenterOwner : WindowStartupLocation.CenterScreen,
                Topmost = owner == null,
            };
            if (owner != null) Window.Owner = owner;
            var root = new StackPanel { Margin = new Thickness(24, 20, 24, 20) };
            root.Children.Add(Body);
            root.Children.Add(buttons);
            Window.Content = root;
        }

        public TextBlock Text(string text, double size = 14, bool bold = false)
        {
            var t = new TextBlock { Text = text, TextWrapping = TextWrapping.Wrap, FontSize = size, Margin = new Thickness(0, 0, 0, 10) };
            if (bold) t.FontWeight = FontWeights.SemiBold;
            Body.Children.Add(t);
            return t;
        }

        public Button Button(string text, bool primary, bool? result)
        {
            var b = new Button { Content = text, MinWidth = 96, Margin = new Thickness(8, 0, 0, 0), IsDefault = primary, IsCancel = result == false };
            if (primary) b.SetResourceReference(FrameworkElement.StyleProperty, "AccentButtonStyle");
            b.Click += (_, _) => Window.DialogResult = result;
            buttons.Children.Add(b);
            return b;
        }

        public bool Show() => Window.ShowDialog() == true;
    }

    public static Window? Visible(Window? w) => w is { IsVisible: true } ? w : null;

    public static void Info(Window? owner, string title, string message)
    {
        var s = new Shell(Visible(owner), title);
        s.Text(message);
        s.Button("OK", primary: true, result: true).IsCancel = true;
        s.Show();
    }

    /// <summary>Shows an error and writes it (with the exception details, if any) to the log.</summary>
    public static void Error(Window? owner, string message, Exception? ex = null)
    {
        Log.Problem(message, ex);
        Info(owner, "Claude Profiles", message);
    }

    public static bool Confirm(Window? owner, string title, string message, string yes = "Ja", string no = "Nee")
    {
        var s = new Shell(Visible(owner), title);
        s.Text(message);
        s.Button(yes, primary: true, result: true);
        s.Button(no, primary: false, result: false);
        return s.Show();
    }

    /// <summary>Asks for a line of text. Returns null when cancelled.</summary>
    public static string? Prompt(Window? owner, string title, string label, string? initial = null, string ok = "OK")
    {
        var s = new Shell(Visible(owner), title);
        s.Text(label);
        var box = new TextBox { Text = initial ?? "", Margin = new Thickness(0, 4, 0, 0) };
        s.Body.Children.Add(box);
        var okButton = s.Button(ok, primary: true, result: true);
        s.Button("Annuleren", primary: false, result: false);
        okButton.IsEnabled = box.Text.Trim().Length > 0;
        box.TextChanged += (_, _) => okButton.IsEnabled = box.Text.Trim().Length > 0;
        s.Window.Loaded += (_, _) => { box.Focus(); box.SelectAll(); };
        return s.Show() ? box.Text.Trim() : null;
    }

    /// <summary>Confirms removing a profile. deleteData is only offered for folders that may be deleted.</summary>
    public static bool ConfirmRemove(Window? owner, Profile p, bool canDeleteData, out bool deleteData)
    {
        var s = new Shell(Visible(owner), "Profiel verwijderen");
        s.Text($"'{p.Name}' uit de lijst verwijderen?", 15, bold: true);
        var box = new CheckBox
        {
            Content = $"Ook de gegevensmap verwijderen (login, geschiedenis):\n{Paths.Pretty(p.FullDataDir)}",
            IsEnabled = canDeleteData,
            Margin = new Thickness(0, 4, 0, 0),
        };
        s.Body.Children.Add(box);
        if (!canDeleteData)
            s.Text(Directory.Exists(p.FullDataDir) ? "Dit is de standaardmap van Claude; die blijft altijd staan." : "De map bestaat niet (meer).", 12).Foreground = Gray;
        s.Button("Verwijderen", primary: true, result: true);
        s.Button("Annuleren", primary: false, result: false);
        bool ok = s.Show();
        deleteData = ok && box.IsChecked == true;
        return ok;
    }

    /// <summary>Shows check results, grouped per profile.</summary>
    public static void ShowChecks(Window? owner, string title, IEnumerable<(string Name, List<CheckResult> Results)> groups)
    {
        var s = new Shell(Visible(owner), title, width: 560);
        var list = new StackPanel();
        foreach (var (name, results) in groups)
        {
            list.Children.Add(new TextBlock { Text = name, FontWeight = FontWeights.SemiBold, FontSize = 15, Margin = new Thickness(0, 6, 0, 4) });
            foreach (var r in results)
            {
                var line = new DockPanel { Margin = new Thickness(4, 2, 0, 2) };
                var icon = new TextBlock { Text = GlyphFor(r.Level), Foreground = BrushFor(r.Level), FontWeight = FontWeights.Bold, Width = 20 };
                DockPanel.SetDock(icon, Dock.Left);
                line.Children.Add(icon);
                line.Children.Add(new TextBlock { Text = r.Message, TextWrapping = TextWrapping.Wrap });
                list.Children.Add(line);
            }
        }
        s.Body.Children.Add(new ScrollViewer { Content = list, MaxHeight = 460, VerticalScrollBarVisibility = ScrollBarVisibility.Auto });
        s.Button("Sluiten", primary: true, result: true).IsCancel = true;
        s.Show();
    }
}
