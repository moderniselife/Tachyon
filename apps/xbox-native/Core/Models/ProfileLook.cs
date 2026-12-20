using System.Collections.Generic;

namespace Tachyon.Core
{
    /// <summary>The colours and icons a profile can pick: the same fixed sets the server accepts.</summary>
    public static class ProfileLook
    {
        public static readonly IReadOnlyList<string> Colors = new[] { "#7C9CFF", "#5EEAD4", "#F0B35A", "#F472B6", "#A78BFA", "#F87171", "#4ADE80", "#38BDF8" };

        public static readonly IReadOnlyList<KeyValuePair<string, string>> Icons = new[]
        {
            new KeyValuePair<string, string>("\U0001F98A", "Fox"), new KeyValuePair<string, string>("\U0001F43C", "Panda"),
            new KeyValuePair<string, string>("\U0001F680", "Rocket"), new KeyValuePair<string, string>("\U0001F319", "Moon"),
            new KeyValuePair<string, string>("\U0001F525", "Fire"), new KeyValuePair<string, string>("\U0001F33F", "Herb"),
            new KeyValuePair<string, string>("\u2B50", "Star"), new KeyValuePair<string, string>("\U0001F3A7", "Headphones"),
        };

        /// <summary>What goes in a profile's circle: its icon, else the first letter of its name.</summary>
        public static string Mark(string name, string icon)
        {
            if (!string.IsNullOrEmpty(icon)) return icon;
            var n = string.IsNullOrWhiteSpace(name) ? "?" : name.Trim();
            return char.ConvertFromUtf32(char.ConvertToUtf32(n, 0)).ToUpperInvariant();
        }
    }

    /// <summary>What Edit profile changes: null = leave as it is; an empty Icon goes back to the first letter.</summary>
    public sealed class ProfileEdit
    {
        public string Name { get; set; }
        public string Color { get; set; }
        public string Icon { get; set; }
    }
}
