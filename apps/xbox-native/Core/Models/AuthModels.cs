using System.Collections.Generic;
using Newtonsoft.Json.Linq;

namespace Tachyon.Core
{
    public sealed class User
    {
        public string Id { get; set; } = "";
        public string Name { get; set; } = "";
        public bool Admin { get; set; }
    }

    public sealed class Profile
    {
        public string Id { get; set; } = "";
        public string Name { get; set; } = "";
        /// <summary>A colour like "#E33A2E" for the avatar, if the profile has one.</summary>
        public string Color { get; set; }
        /// <summary>An emoji shown instead of the first letter of the name, when the profile picked one.</summary>
        public string Icon { get; set; }
        public bool HasPin { get; set; }
        public string MaxRating { get; set; }
        public bool IsDefault { get; set; }
    }

    public sealed class LoginResponse
    {
        public string Token { get; set; } = "";
        public User User { get; set; } = new User();
        public List<Profile> Profiles { get; set; } = new List<Profile>();
    }

    public sealed class SetupNeeded
    {
        public bool Needed { get; set; }
    }

    public sealed class BackdropPosters
    {
        public List<string> Posters { get; set; } = new List<string>();
    }

    public sealed class Credentials
    {
        public string Username { get; set; }
        public string Password { get; set; }
        /// <summary>The authenticator or recovery code, for accounts with two-step sign-in.</summary>
        public string Code { get; set; }
    }

    public sealed class ProfileSelect
    {
        public string ProfileId { get; set; }
        public string Pin { get; set; }
    }

    /// <summary>The settings a person can change on the server for their account (GET and PUT /preferences).</summary>
    public sealed class Preferences
    {
        public string SubtitleLanguage { get; set; }
        public bool AutoSubtitles { get; set; }
        public bool NoKids { get; set; }
        /// <summary>AI dub: the language tag this profile hears films in (null: none) and how it is mixed ("duck" or "voice").</summary>
        public string DubLanguage { get; set; }
        public string DubMix { get; set; }
    }

    /// <summary>Who a new profile is for: a rating limit the server applies on every device.</summary>
    public sealed class Audience
    {
        public Audience(string rating, string label, string hint) { Rating = rating; Label = label; Hint = hint; }
        public string Rating { get; }
        public string Label { get; }
        public string Hint { get; }

        public static readonly Audience[] All =
        {
            new Audience(null, "Everyone", "No limit"),
            new Audience("PG-13", "Older kids", "PG-13 and under"),
            new Audience("PG", "Kids", "PG and under"),
            new Audience("G", "Little kids", "G only"),
        };
    }

    /// <summary>Request bodies for the profile endpoints, where null is meaningful and must be written out.</summary>
    public static class ProfileBodies
    {
        public static string Pin(string pin, string currentPin)
        {
            var o = new JObject { ["pin"] = pin == null ? JValue.CreateNull() : new JValue(pin) };
            if (!string.IsNullOrEmpty(currentPin)) o["currentPin"] = currentPin;
            return o.ToString(Newtonsoft.Json.Formatting.None);
        }

        public static string Rating(string maxRating)
            => new JObject { ["maxRating"] = maxRating == null ? JValue.CreateNull() : new JValue(maxRating) }.ToString(Newtonsoft.Json.Formatting.None);
    }
}
