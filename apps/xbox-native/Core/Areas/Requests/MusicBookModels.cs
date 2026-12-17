using System.Collections.Generic;

namespace Tachyon.Core
{
    // Music and book requests (Android's MusicRequests.kt). Named Rq... so they never clash with the Music and Books areas' own types.

    /// <summary>An album on MusicBrainz, with whether the library has it and whether you asked for it.</summary>
    public sealed class RqMusicAlbum
    {
        public string Mbid { get; set; } = "";
        public string Title { get; set; } = "";
        public string Artist { get; set; } = "";
        public string ArtistMbid { get; set; }
        public int? Year { get; set; }
        public string Type { get; set; } = "";
        public bool Studio { get; set; }
        public string Cover { get; set; } = "";
        public bool InLibrary { get; set; }
        public string Requested { get; set; }
    }

    public sealed class RqMusicArtist
    {
        public string Mbid { get; set; } = "";
        public string Name { get; set; } = "";
        public string Disambiguation { get; set; }
        public string Country { get; set; }
        public string Requested { get; set; }
    }

    public sealed class RqMusicSearch
    {
        public List<RqMusicArtist> Artists { get; set; } = new List<RqMusicArtist>();
        public List<RqMusicAlbum> Albums { get; set; } = new List<RqMusicAlbum>();
    }

    /// <summary>A song on an artist's or album's page: the id is a MusicBrainz recording id or "dz:id".</summary>
    public sealed class RqMusicSong
    {
        public string Id { get; set; } = "";
        public string Title { get; set; } = "";
        public string Artist { get; set; } = "";
        public string Album { get; set; }
        public int? Seconds { get; set; }
        public string Cover { get; set; }
        public int? Position { get; set; }
        public bool InLibrary { get; set; }
        public string Requested { get; set; }
    }

    public sealed class RqMusicArtistInfo
    {
        public string Mbid { get; set; } = "";
        public string Name { get; set; } = "";
        public string Image { get; set; }
        public string Disambiguation { get; set; }
        public string Country { get; set; }
    }

    /// <summary>An artist's page for music to request.</summary>
    public sealed class RqMusicArtistPage
    {
        public RqMusicArtistInfo Artist { get; set; } = new RqMusicArtistInfo();
        public string Requested { get; set; }
        public List<RqMusicSong> Songs { get; set; } = new List<RqMusicSong>();
        public List<RqMusicAlbum> Albums { get; set; } = new List<RqMusicAlbum>();
        public List<RqMusicAlbum> OtherAlbums { get; set; } = new List<RqMusicAlbum>();
        public List<RqMusicAlbum> Singles { get; set; } = new List<RqMusicAlbum>();
    }

    /// <summary>An album's page for music to request.</summary>
    public sealed class RqMusicAlbumPage
    {
        public RqMusicAlbum Album { get; set; } = new RqMusicAlbum();
        public List<RqMusicSong> Songs { get; set; } = new List<RqMusicSong>();
    }

    public sealed class RqArtistAlbums
    {
        public List<RqMusicAlbum> Albums { get; set; } = new List<RqMusicAlbum>();
        public string Requested { get; set; }
    }

    public sealed class RqMusicRequest
    {
        public string Id { get; set; } = "";
        /// <summary>artist, album or track.</summary>
        public string Kind { get; set; } = "";
        public string Mbid { get; set; } = "";
        public string Title { get; set; } = "";
        public string Artist { get; set; }
        public int? Year { get; set; }
        public string Cover { get; set; }
        public bool Watch { get; set; }
        public string ParentId { get; set; }
        public string Status { get; set; } = "";
        public string Detail { get; set; }
        public string UserName { get; set; } = "";
        public string CreatedAt { get; set; } = "";
    }

    public sealed class RqMusicRequestList
    {
        public List<RqMusicRequest> Requests { get; set; } = new List<RqMusicRequest>();
        public bool CanManage { get; set; }
    }

    /// <summary>The answer to asking for music or a book.</summary>
    public sealed class RqRequested
    {
        public string Id { get; set; }
        public string Status { get; set; } = "";
        public string Title { get; set; } = "";
        public int? Albums { get; set; }
    }

    /// <summary>A book on Open Library, with whether a books library has it in the asked form.</summary>
    public sealed class RqBookHit
    {
        public string Work { get; set; } = "";
        public string Title { get; set; } = "";
        public string Author { get; set; }
        public int? Year { get; set; }
        public string Cover { get; set; }
        public bool InLibrary { get; set; }
        public string Requested { get; set; }
    }

    public sealed class RqBookSearch
    {
        public List<RqBookHit> Books { get; set; } = new List<RqBookHit>();
    }

    public sealed class RqBookRequest
    {
        public string Id { get; set; } = "";
        /// <summary>audiobook or ebook.</summary>
        public string Kind { get; set; } = "";
        public string Work { get; set; } = "";
        public string Title { get; set; } = "";
        public string Author { get; set; }
        public int? Year { get; set; }
        public string Cover { get; set; }
        public string Status { get; set; } = "";
        public string Detail { get; set; }
        public string UserName { get; set; } = "";
        public string CreatedAt { get; set; } = "";
    }

    public sealed class RqBookRequestList
    {
        public List<RqBookRequest> Requests { get; set; } = new List<RqBookRequest>();
        public bool CanManage { get; set; }
    }
}
