using Tachyon.XboxNative.BookScreens;

namespace Tachyon.XboxNative.Shell
{
    public static partial class RouteTable
    {
        /// <summary>One book's page; the parameter is the book id.</summary>
        public const string Book = "book";
        /// <summary>The reader for an ebook or comic (the web reader); the parameter is the book id.</summary>
        public const string BookReader = "book-reader";
        /// <summary>The audiobook player; the parameter is the book id.</summary>
        public const string Audiobook = "audiobook";

        // A books library (the parameter is the library id), a book's page, and its reader or audiobook player.
        static partial void RegisterBooks(Router r)
        {
            r.Map<BooksPage>(Books);
            r.Map<BookPage>(Book);
            r.Map<BookReaderPage>(BookReader);
            r.Map<AudiobookPage>(Audiobook);
        }
    }
}
