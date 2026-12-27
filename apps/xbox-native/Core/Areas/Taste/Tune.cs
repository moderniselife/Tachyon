using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;
using Newtonsoft.Json.Linq;

namespace Tachyon.Core
{
    // "Tune your recommendations" (Android's data/Tune.kt): genres to love or avoid, then one title at a time.

    /// <summary>One title to ask about.</summary>
    public sealed class TuneCard
    {
        public string Id { get; set; } = "";
        public string Title { get; set; } = "";
        public int? Year { get; set; }
        public Art Art { get; set; }
        public string Overview { get; set; }
        public int? RuntimeMin { get; set; }
        public double? Rating { get; set; }
        /// <summary>YouTube video id of its trailer.</summary>
        public string TrailerKey { get; set; }
    }

    public sealed class TuneNext
    {
        public List<TuneCard> Items { get; set; } = new List<TuneCard>();
    }

    public sealed class TunePromptState
    {
        public bool Show { get; set; }
    }

    public static class TuneLogic
    {
        /// <summary>Fetch more when this few are left.</summary>
        public const int Low = 3;

        /// <summary>A genre chip: love, then avoid, then neither.</summary>
        public static GenrePicks Cycle(GenrePicks picks, string id)
        {
            var love = picks.Love.Where(g => g != id).ToList();
            var avoid = picks.Avoid.Where(g => g != id).ToList();
            if (picks.Love.Contains(id)) avoid.Add(id);
            else if (!picks.Avoid.Contains(id)) love.Add(id);
            return new GenrePicks { Love = love, Avoid = avoid };
        }

        /// <summary>Newly fetched cards join the end, minus those already queued or answered.</summary>
        public static void Merge(List<TuneCard> queue, IEnumerable<TuneCard> fresh, ICollection<string> answered)
        {
            foreach (var c in fresh)
                if (!answered.Contains(c.Id) && queue.All(q => q.Id != c.Id)) queue.Add(c);
        }

        public static string Meta(TuneCard c) => string.Join(" · ", new[]
        {
            c.Year?.ToString(),
            c.RuntimeMin == null ? null : c.RuntimeMin + " min",
            c.Rating == null ? null : "★ " + c.Rating.Value.ToString("0.0", System.Globalization.CultureInfo.InvariantCulture),
        }.Where(s => s != null));
    }

    public partial class ApiClient
    {
        public async Task<List<TuneCard>> TuneNextAsync(CancellationToken ct = default(CancellationToken))
            => (await GetAsync<TuneNext>("/taste/next", Query("count", "10"), ct: ct).ConfigureAwait(false))?.Items ?? new List<TuneCard>();

        public Task RateTitleAsync(string titleId, string rating, CancellationToken ct = default(CancellationToken))
            => PostUnitAsync("/taste/rate", new JObject { ["titleId"] = titleId, ["rating"] = rating }, ct);

        public async Task<bool> TunePromptAsync(CancellationToken ct = default(CancellationToken))
            => (await GetAsync<TunePromptState>("/taste/prompt", ct: ct).ConfigureAwait(false))?.Show ?? false;

        public Task TunePromptActionAsync(string action, CancellationToken ct = default(CancellationToken))
            => PostUnitAsync("/taste/prompt", new JObject { ["action"] = action }, ct);
    }
}
