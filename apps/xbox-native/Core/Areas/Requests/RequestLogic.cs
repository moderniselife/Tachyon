namespace Tachyon.Core
{
    /// <summary>Requests screen helpers (RequestLogic in Android's Logic4.kt, requestState() in NewHot.kt).</summary>
    public static class RequestLogic
    {
        /// <summary>Labels for Seerr's status (search hits) and the request status (your requests).</summary>
        public static string StatusLabel(string status)
        {
            switch (status)
            {
                case "none": return "Not requested";
                case "pending": return "Waiting for approval";
                case "processing":
                case "sent": return "Downloading";
                case "searching": return "Searching";
                case "partial": return "Partly available";
                case "available": return "Available";
                case "approved": return "Approved";
                case "declined": return "Declined";
                case "failed": return "Not found yet";
                default:
                    return string.IsNullOrEmpty(status) ? "" : char.ToUpperInvariant(status[0]) + status.Substring(1);
            }
        }

        /// <summary>The dot and words beside a request.</summary>
        public static RequestState State(string status)
        {
            switch (status)
            {
                case "available": return new RequestState("ready", "Ready to watch");
                case "pending": return new RequestState("wait", StatusLabel(status));
                case "declined":
                case "failed": return new RequestState("muted", StatusLabel(status));
                case "sent":
                case "searching": return new RequestState("accent", StatusLabel(status));
                default: return new RequestState("accent", "Approved");
            }
        }

        public static string KindLabel(string mediaType) => mediaType == "tv" ? "Series" : "Film";

        /// <summary>"2019 · Series"</summary>
        public static string Meta(int? year, string mediaType) =>
            year == null ? KindLabel(mediaType) : year.Value.ToString(System.Globalization.CultureInfo.InvariantCulture) + " · " + KindLabel(mediaType);

        public static string RequestLabel(OutsideHit h) => h.MediaType == "tv" ? "Request all seasons" : "Request";

        /// <summary>Whether a search hit can still be requested.</summary>
        public static bool CanRequest(OutsideHit h, bool profileCanRequest) =>
            profileCanRequest && h.TitleId == null && h.Status == "none";

        /// <summary>Only show the screen when the server says it is on.</summary>
        public static bool Visible(TitleRequestsStatus s) => s != null && s.Enabled;

        /// <summary>The key a hit is remembered by within one visit: "movie-603".</summary>
        public static string Key(OutsideHit h) => h.MediaType + "-" + h.TmdbId.ToString(System.Globalization.CultureInfo.InvariantCulture);
    }
}
