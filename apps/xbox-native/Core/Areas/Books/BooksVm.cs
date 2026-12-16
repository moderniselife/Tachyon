using System;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    /// <summary>
    /// A books library's grid for one kind chip: All, Ebooks, Comics or Audiobooks (BooksScreen in Android's MediaScreens.kt).
    /// Each chip gets a fresh list (<see cref="List"/>); the screen binds the poster grid to it.
    /// </summary>
    public sealed class BooksVm
    {
        readonly ApiClient api;

        public BooksVm(ApiClient api, string libraryId)
        {
            this.api = api ?? throw new ArgumentNullException(nameof(api));
            LibraryId = libraryId;
            Kind = "all";
            List = Make();
        }

        public string LibraryId { get; }
        public string Kind { get; private set; }
        public TitleListVm List { get; private set; }

        TitleListVm Make()
        {
            var kind = BookLogic.KindQuery(Kind);
            return new TitleListVm(async cursor => BookLogic.AsCards(await api.BooksAsync(LibraryId, kind, cursor)));
        }

        /// <summary>Switches chip: a new list, to bind and start.</summary>
        public TitleListVm Choose(string kind)
        {
            Kind = string.IsNullOrEmpty(kind) ? "all" : kind;
            List = Make();
            return List;
        }
    }

    /// <summary>One book's page (BookVm in Android's Vms2.kt).</summary>
    public sealed class BookVm : Observable
    {
        readonly ApiClient api;
        BookDetail book;
        bool loading = true;
        string error;

        public BookVm(ApiClient api, string id)
        {
            this.api = api ?? throw new ArgumentNullException(nameof(api));
            Id = id;
        }

        public string Id { get; }
        public BookDetail Book { get => book; private set => Set(ref book, value); }
        public bool Loading { get => loading; private set => Set(ref loading, value); }
        /// <summary>A plain sentence when loading failed; null otherwise.</summary>
        public string Error { get => error; private set => Set(ref error, value); }

        public async Task StartAsync()
        {
            Loading = true;
            Error = null;
            try { Book = await api.BookAsync(Id); if (Book == null) Error = "That book isn't here any more."; }
            catch (Exception e) { Error = Friendly.Message(e); }
            finally { Loading = false; }
        }
    }
}
