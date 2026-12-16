using System.Collections.Generic;
using System.Threading;
using System.Threading.Tasks;
using Newtonsoft.Json.Linq;

namespace Tachyon.Core
{
    // Taste onboarding and Discover (Android's ApiClient.kt: taste(), saveTaste(), tasteGenres(), tasteCandidates(),
    // discover(), notInterested(), recordDiscoverOpen()).
    public partial class ApiClient
    {
        public async Task<Taste> TasteAsync(CancellationToken ct = default(CancellationToken))
            => await GetAsync<Taste>("/taste", ct: ct).ConfigureAwait(false) ?? new Taste();

        public Task<Taste> SaveTasteAsync(TasteUpdate update, CancellationToken ct = default(CancellationToken))
            => PutAsync<Taste>("/taste", update, ct);

        public async Task<List<GenreOption>> TasteGenresAsync(CancellationToken ct = default(CancellationToken))
            => await GetAsync<List<GenreOption>>("/taste/genres", ct: ct).ConfigureAwait(false) ?? new List<GenreOption>();

        /// <summary>GET /taste/titles: shows or movies ("show" or "movie") to pick from, narrowed by what was typed.</summary>
        public async Task<List<TitleCard>> TasteCandidatesAsync(string kind, string query, CancellationToken ct = default(CancellationToken))
        {
            var r = await GetAsync<SearchResult>("/taste/titles", Query("kind", kind, "q", (query ?? "").Trim()), ct: ct).ConfigureAwait(false);
            return r?.Items ?? new List<TitleCard>();
        }

        /// <summary>GET /discover: pick is which "something else" the person is on (0 is the first); genre narrows it.</summary>
        public async Task<DiscoverPage> DiscoverAsync(int pick, string genre, CancellationToken ct = default(CancellationToken))
            => await GetAsync<DiscoverPage>("/discover",
                Query("pick", pick > 0 ? pick.ToString(System.Globalization.CultureInfo.InvariantCulture) : null, "genre", genre), ct: ct).ConfigureAwait(false)
               ?? new DiscoverPage();

        public Task NotInterestedAsync(string titleId, CancellationToken ct = default(CancellationToken))
            => PostUnitAsync("/titles/" + System.Uri.EscapeDataString(titleId) + "/not-interested", null, ct);

        /// <summary>Tells the server a Discover card was opened, so it learns. Failures are ignored.</summary>
        public async Task RecordDiscoverOpenAsync(string titleId, CancellationToken ct = default(CancellationToken))
        {
            try
            {
                await PostUnitAsync("/taste/events", new JObject { ["titleId"] = titleId, ["kind"] = "open", ["source"] = "discover" }, ct).ConfigureAwait(false);
            }
            catch (System.Exception)
            {
                // a taste event is never worth an error on screen
            }
        }
    }
}
