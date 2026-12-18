using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Text;

namespace Tachyon.Core
{
    public enum SearchEntryKind { Title, Artist, Album, Book }

    /// <summary>
    /// One search result: something the library has, or something that can only be requested (SearchEntry in Android's
    /// SearchMix.kt). Films and shows use Library / Outside (TMDB); music and books the artist, album and book fields.
    /// </summary>
    public sealed class SearchEntry
    {
        // films and shows
        public TitleCard Library { get; set; }
        public OutsideHit Outside { get; set; }
        // music
        public ArtistCard LibraryArtist { get; set; }
        public AlbumCard LibraryAlbum { get; set; }
        public RqMusicArtist AskArtist { get; set; }
        public RqMusicAlbum AskAlbum { get; set; }
        // books (audiobook or ebook)
        public BookCard LibraryBook { get; set; }
        public RqBookHit AskBook { get; set; }
        /// <summary>audiobook or ebook, for a book that can be requested.</summary>
        public string BookKind { get; set; }

        /// <summary>Set once the chip has asked for it in this session.</summary>
        public bool AskedHere { get; set; }

        public SearchEntryKind Kind => Library != null || Outside != null ? SearchEntryKind.Title
            : LibraryArtist != null || AskArtist != null ? SearchEntryKind.Artist
            : LibraryAlbum != null || AskAlbum != null ? SearchEntryKind.Album : SearchEntryKind.Book;

        public bool InLibrary => Library != null || LibraryArtist != null || LibraryAlbum != null || LibraryBook != null;

        public string Title => Library != null ? Library.Title : Outside != null ? Outside.Title
            : LibraryArtist != null ? LibraryArtist.Name : AskArtist != null ? AskArtist.Name
            : LibraryAlbum != null ? LibraryAlbum.Title : AskAlbum != null ? AskAlbum.Title
            : LibraryBook != null ? LibraryBook.Title : AskBook.Title;

        /// <summary>The line under the name: "2022 · Series", an artist, an author.</summary>
        public string Subtitle
        {
            get
            {
                if (Library != null) return Library.Meta ?? "";
                if (Outside != null) return string.Join(" \u00B7 ", new[] { Outside.Year?.ToString(), Outside.MediaType == "tv" ? "Series" : "Film" }.Where(x => !string.IsNullOrEmpty(x)));
                if (LibraryArtist != null) return "Artist";
                if (AskArtist != null) return string.Join(" \u00B7 ", new[] { "Artist", AskArtist.Disambiguation, AskArtist.Country }.Where(x => !string.IsNullOrEmpty(x)));
                if (LibraryAlbum != null) return LibraryAlbum.Artist ?? "";
                if (AskAlbum != null) return string.Join(" \u00B7 ", new[] { AskAlbum.Artist, AskAlbum.Year?.ToString() }.Where(x => !string.IsNullOrEmpty(x)));
                if (LibraryBook != null) return LibraryBook.Author ?? LibraryBook.Meta ?? "";
                return string.Join(" \u00B7 ", new[] { AskBook.Author, AskBook.Year?.ToString() }.Where(x => !string.IsNullOrEmpty(x)));
            }
        }

        /// <summary>The picture: a server path for the library's, a full address for what can be requested (or null).</summary>
        public string Cover => Library != null ? Library.Art?.Poster : Outside != null ? Outside.Poster
            : LibraryArtist != null ? LibraryArtist.Art?.Poster : AskArtist != null ? null
            : LibraryAlbum != null ? LibraryAlbum.Art?.Poster : AskAlbum != null ? AskAlbum.Cover
            : LibraryBook != null ? LibraryBook.Art?.Poster : AskBook.Cover;

        /// <summary>Albums are square covers; books, films and shows are 2:3 posters; artists are shown square.</summary>
        public bool Square => Kind == SearchEntryKind.Artist || Kind == SearchEntryKind.Album;

        /// <summary>A stable name for the entry (what a request is keyed by).</summary>
        public string Key => Library != null ? "title:" + Library.Id : Outside != null ? "tmdb:" + Outside.MediaType + ":" + Outside.TmdbId
            : LibraryArtist != null ? "artist:" + LibraryArtist.Id : AskArtist != null ? "ask-artist:" + AskArtist.Mbid
            : LibraryAlbum != null ? "album:" + LibraryAlbum.Id : AskAlbum != null ? "ask-album:" + AskAlbum.Mbid
            : LibraryBook != null ? "book:" + LibraryBook.Id : "ask-book:" + AskBook.Work;

        /// <summary>Seerr's or Tachyon's status of the ask, if there is one.</summary>
        string Status => Outside != null ? Outside.Status : AskArtist != null ? AskArtist.Requested : AskAlbum != null ? AskAlbum.Requested : AskBook?.Requested;

        /// <summary>The small label on the poster: play (in the library), request, or requested.</summary>
        public string Pill => InLibrary ? "play"
            : AskedHere || (Outside != null ? Outside.Asked : SearchMix.IsRequested(Status)) ? "requested" : "request";
    }

    /// <summary>Library and not-in-library results in one list, best match first (SearchMix in Android and TachyonKit).</summary>
    public static class SearchMix
    {
        /// <summary>Lowercase, no accents, no punctuation, single spaces.</summary>
        public static string Fold(string s)
        {
            if (string.IsNullOrEmpty(s)) return "";
            var d = s.Replace("&", " and ").Normalize(NormalizationForm.FormD);
            var sb = new StringBuilder();
            var space = true;
            foreach (var ch in d)
            {
                var cat = CharUnicodeInfo.GetUnicodeCategory(ch);
                if (cat == UnicodeCategory.NonSpacingMark) continue;
                if (char.IsLetterOrDigit(ch)) { sb.Append(char.ToLowerInvariant(ch)); space = false; }
                else if (!space) { sb.Append(' '); space = true; }
            }
            return sb.ToString().Trim();
        }

        /// <summary>0 exact title, 1 starts with the text, 2 contains it, 3 anything else.</summary>
        public static int Score(string query, string title)
        {
            var q = Fold(query);
            var t = Fold(title);
            if (q.Length == 0) return 3;
            if (t == q) return 0;
            if (t.StartsWith(q, StringComparison.Ordinal)) return 1;
            if (t.Contains(q)) return 2;
            return 3;
        }

        /// <summary>
        /// Films and shows: what the library found and what it doesn't have, ordered by how well the name matches the
        /// text; equal scores keep the library first, then the server's own order. A hit with a TitleId is the
        /// library's own and is left out here.
        /// </summary>
        public static List<SearchEntry> Titles(IEnumerable<TitleCard> library, IEnumerable<OutsideHit> outside, string query)
        {
            var all = library.Select(c => new SearchEntry { Library = c })
                .Concat((outside ?? Enumerable.Empty<OutsideHit>()).Where(h => h.TitleId == null).Select(h => new SearchEntry { Outside = h }))
                .ToList();
            return all.Select((e, i) => new { e, i, s = Score(query, e.Title) })
                .OrderBy(x => x.s).ThenBy(x => x.i)
                .Select(x => x.e).ToList();
        }

        /// <summary>A requestable music or book hit reads "requested" once someone has asked (Tachyon's own statuses).</summary>
        public static bool IsRequested(string status) =>
            status == "pending" || status == "processing" || status == "approved" || status == "searching" || status == "sent";

        static List<SearchEntry> Rank(List<SearchEntry> all, string query) =>
            all.Select((e, i) => new { e, i, s = Score(query, e.Title) }).OrderBy(x => x.s).ThenBy(x => x.i).Select(x => x.e).ToList();

        /// <summary>Artists the library has and ones it doesn't (MusicBrainz), best match first. Ones the library already shows are left out.</summary>
        public static List<SearchEntry> Artists(IEnumerable<ArtistCard> library, IEnumerable<RqMusicArtist> requestable, string query)
        {
            var lib = (library ?? Enumerable.Empty<ArtistCard>()).ToList();
            var have = new HashSet<string>(lib.Select(a => Fold(a.Name)));
            var all = lib.Select(a => new SearchEntry { LibraryArtist = a })
                .Concat((requestable ?? Enumerable.Empty<RqMusicArtist>()).Where(a => !have.Contains(Fold(a.Name))).Select(a => new SearchEntry { AskArtist = a })).ToList();
            return Rank(all, query);
        }

        public static List<SearchEntry> Albums(IEnumerable<AlbumCard> library, IEnumerable<RqMusicAlbum> requestable, string query)
        {
            var lib = (library ?? Enumerable.Empty<AlbumCard>()).ToList();
            var have = new HashSet<string>(lib.Select(a => Fold(a.Title + " " + a.Artist)));
            var all = lib.Select(a => new SearchEntry { LibraryAlbum = a })
                .Concat((requestable ?? Enumerable.Empty<RqMusicAlbum>()).Where(a => !a.InLibrary && !have.Contains(Fold(a.Title + " " + a.Artist))).Select(a => new SearchEntry { AskAlbum = a })).ToList();
            return Rank(all, query);
        }

        /// <summary>Books of one form (audiobook or ebook) the library has and ones it doesn't (Open Library), best match first.</summary>
        public static List<SearchEntry> Books(IEnumerable<BookCard> library, IEnumerable<RqBookHit> requestable, string kind, string query)
        {
            var lib = (library ?? Enumerable.Empty<BookCard>()).ToList();
            var have = new HashSet<string>(lib.Select(b => Fold(b.Title + " " + (b.Author ?? ""))));
            var all = lib.Select(b => new SearchEntry { LibraryBook = b })
                .Concat((requestable ?? Enumerable.Empty<RqBookHit>()).Where(b => !b.InLibrary && !have.Contains(Fold(b.Title + " " + (b.Author ?? "")))).Select(b => new SearchEntry { AskBook = b, BookKind = kind })).ToList();
            return Rank(all, query);
        }
    }

    /// <summary>What the chip on a search result does (the same rules in every app).</summary>
    public enum ChipAction { None, Play, RequestNow, OpenPage }

    public static class SearchChips
    {
        /// <summary>
        /// Play for what the library has. For something to request: nothing once it is asked for or when the profile can't
        /// request; films, albums and books are asked for in one tap; a show (which seasons?) and an artist (which albums?)
        /// open their request page.
        /// </summary>
        public static ChipAction ActionFor(SearchEntry e, bool canRequest)
        {
            if (e.InLibrary) return ChipAction.Play;
            if (e.Pill == "requested" || !canRequest) return ChipAction.None;
            if (e.Kind == SearchEntryKind.Artist) return ChipAction.OpenPage;
            if (e.Kind == SearchEntryKind.Title && e.Outside.MediaType != "movie") return ChipAction.OpenPage;
            return ChipAction.RequestNow;
        }

        /// <summary>What is said for the chip: "Play Ted", "Request Ted", "Listen to Dune", "Read Dune".</summary>
        public static string Label(SearchEntry e)
        {
            if (!e.InLibrary) return "Request " + e.Title;
            if (e.Kind == SearchEntryKind.Book) return (e.LibraryBook.Kind == "audiobook" ? "Listen to " : "Read ") + e.Title;
            return "Play " + e.Title;
        }

        /// <summary>A film plays itself; a show plays its next (or resumed) episode, or its own id when the server has none.</summary>
        public static string PlayTargetId(bool isShow, string id, string nextId) => isShow ? (string.IsNullOrEmpty(nextId) ? id : nextId) : id;
    }
}
