using System;
using System.Threading;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    // Settings > Discord (Android's ApiClient.kt: discordStatus(), discordCode(), discordUnlink()).
    public partial class ApiClient
    {
        public Task<DiscordStatus> DiscordStatusAsync(CancellationToken ct = default(CancellationToken)) => GetAsync<DiscordStatus>("/me/discord", ct: ct);

        /// <summary>A new six-letter code (any earlier one stops working). It works for ten minutes.</summary>
        public Task<DiscordCode> DiscordCodeAsync(CancellationToken ct = default(CancellationToken)) => PostAsync<DiscordCode>("/me/discord/code", null, ct);

        public Task DiscordUnlinkAsync() => DeleteAsync("/me/discord");
    }

    /// <summary>Whether this account is linked to a Discord account, and what to tell someone who wants to link.</summary>
    public sealed class DiscordStatus
    {
        public bool Linked { get; set; }
        public string DiscordId { get; set; }
        public DateTime? LinkedAt { get; set; }
        public string Hint { get; set; }
    }

    public sealed class DiscordCode
    {
        public string Code { get; set; } = "";
        public DateTime? ExpiresAt { get; set; }
        /// <summary>What to do with the code ("Send this code to ..."; the word CODE stands for it).</summary>
        public string Hint { get; set; }
    }
}
