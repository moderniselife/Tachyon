import { keepPreviousData, useInfiniteQuery, useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from './client';
import type { AlbumCard, AlbumDetail, ArtistCard, ArtistDetail, BookCard, Lyrics, BookDetail, MusicSearch, PhotoBucket, PhotoCard, PhotoDetail, PhotoFolder, SeriesCard } from './types';

export const mkeys = {
  albums: (lib: string, sort: string, q: string) => ['music', 'albums', lib, sort, q] as const,
  artists: (lib: string, q: string) => ['music', 'artists', lib, q] as const,
  album: (id: string) => ['music', 'album', id] as const,
  artist: (id: string) => ['music', 'artist', id] as const,
  musicSearch: (q: string) => ['music', 'search', q] as const,
  lyrics: (id: string) => ['music', 'lyrics', id] as const,
  photos: (lib: string, month: string, folder: string, sort: string) => ['photos', 'list', lib, month, folder, sort] as const,
  photo: (id: string) => ['photos', 'detail', id] as const,
  months: (lib: string) => ['photos', 'months', lib] as const,
  folders: (lib: string) => ['photos', 'folders', lib] as const,
  books: (lib: string, kind: string, filter: string, sort: string, q: string) => ['books', 'list', lib, kind, filter, sort, q] as const,
  book: (id: string) => ['books', 'detail', id] as const,
  continue: (lib: string) => ['books', 'continue', lib] as const,
  series: (lib: string) => ['books', 'series', lib] as const,
};

function infinite<T>(key: readonly unknown[], path: string, params: Record<string, string | number | undefined>, limit: number) {
  return {
    queryKey: key,
    initialPageParam: null as string | null,
    queryFn: ({ pageParam, signal }: { pageParam: string | null; signal: AbortSignal }) => api.page<T>(path, { cursor: pageParam, limit, params, signal }),
    getNextPageParam: (last: { nextCursor: string | null }) => last.nextCursor,
  };
}

export const useAlbums = (library: string, sort: string, q: string) =>
  useInfiniteQuery(infinite<AlbumCard>(mkeys.albums(library, sort, q), '/music/albums', { library, sort, q }, 60));
export const useArtists = (library: string, q: string) => useInfiniteQuery(infinite<ArtistCard>(mkeys.artists(library, q), '/music/artists', { library, q }, 60));
export const useAlbum = (id: string) => useQuery({ queryKey: mkeys.album(id), queryFn: ({ signal }) => api.get<AlbumDetail>(`/music/albums/${id}`, undefined, signal) });
export const useArtist = (id: string) => useQuery({ queryKey: mkeys.artist(id), queryFn: ({ signal }) => api.get<ArtistDetail>(`/music/artists/${id}`, undefined, signal) });
export const useLyrics = (id: string | null) =>
  useQuery({ queryKey: mkeys.lyrics(id ?? ''), queryFn: ({ signal }) => api.get<Lyrics>(`/music/tracks/${id}/lyrics`, undefined, signal), enabled: !!id, staleTime: Infinity });
export const useMusicSearch = (q: string) =>
  useQuery({ queryKey: mkeys.musicSearch(q), queryFn: ({ signal }) => api.get<MusicSearch>('/music/search', { q }, signal), enabled: q.trim().length > 1, placeholderData: keepPreviousData });

export const usePhotos = (library: string, month: string, folder: string, sort: string) =>
  useInfiniteQuery(infinite<PhotoCard>(mkeys.photos(library, month, folder, sort), '/photos', { library, month, folder, sort: sort === 'newest' ? undefined : sort }, 200));
export const usePhoto = (id: string | null) =>
  useQuery({ queryKey: mkeys.photo(id ?? ''), queryFn: ({ signal }) => api.get<PhotoDetail>(`/photos/${id}`, undefined, signal), enabled: !!id });
export const usePhotoMonths = (library: string) => useQuery({ queryKey: mkeys.months(library), queryFn: ({ signal }) => api.get<PhotoBucket[]>('/photos/months', { library }, signal) });
export const usePhotoFolders = (library: string) => useQuery({ queryKey: mkeys.folders(library), queryFn: ({ signal }) => api.get<PhotoFolder[]>('/photos/folders', { library }, signal) });

export const useBooks = (library: string, kind: string, filter: string, sort: string, q: string) =>
  useInfiniteQuery(infinite<BookCard>(mkeys.books(library, kind, filter, sort, q), '/books', { library, kind, filter, sort, q }, 60));
export const useBook = (id: string) => useQuery({ queryKey: mkeys.book(id), queryFn: ({ signal }) => api.get<BookDetail>(`/books/${id}`, undefined, signal) });
export const useContinueReading = (library: string) => useQuery({ queryKey: mkeys.continue(library), queryFn: ({ signal }) => api.get<BookCard[]>('/books/continue', { library }, signal) });
export const useBookSeries = (library: string) => useQuery({ queryKey: mkeys.series(library), queryFn: ({ signal }) => api.get<SeriesCard[]>('/books/series', { library }, signal) });

/** Save the reading position (fire and forget; keepalive so it survives leaving the page). */
export function useSaveProgress(id: string) {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (p: { position: string; percent: number; finished?: boolean }) => api.put(`/books/${id}/progress`, p),
    onSuccess: () => {
      void qc.invalidateQueries({ queryKey: ['books', 'continue'] });
    },
  });
}

// ---- picks (music and books) ----

/** What the picks pages add on top of their rows (older servers send none of it). */
export interface PicksExtras<T> {
  /** Tonight's pick: one item and why it's there. */
  pick?: { item: T; reason: string } | null;
  /** Genre chips: pass `id` back as `genre`. */
  genres?: { id: string; name: string }[];
  /** The heading over the suggestions to request. */
  suggestedTitle?: string;
  /** Set when there's nothing to show yet: what's missing and what to do. */
  empty?: { title: string; message: string; canRequest: boolean } | null;
  canRequest?: boolean;
}

/** Something to request on Music or Books Discover: an artist (`id` its MusicBrainz id) or a
 *  book (`id` its Open Library work), with a picture. */
export interface WantedItem {
  kind: 'artist' | 'book';
  id: string;
  title: string;
  subtitle?: string | null;
  image?: string | null;
  /** This profile already asked for it: the request's status (pending, approved, searching, sent,
   *  available, failed). Older servers leave it out. */
  requested?: string | null;
}

/** A row of things to request, placed after the first `after` library rows. */
export interface WantedRow {
  id: string;
  title: string;
  after: number;
  items: WantedItem[];
}

export interface MusicPicks extends PicksExtras<AlbumCard> {
  /** Artists to request, with pictures, among the rows (older servers: absent; use suggestedArtists). */
  requestRows?: WantedRow[];
  rows: { id: string; title: string; items: AlbumCard[] }[];
  /** Artists like the ones this profile plays that the library doesn't have (when music can be requested). */
  suggestedArtists: { mbid: string; name: string }[];
}

export interface BookPicks extends PicksExtras<BookCard> {
  /** Books to request, with covers, among the rows (older servers: absent; use suggestedBooks). */
  requestRows?: WantedRow[];
  rows: { id: string; title: string; items: BookCard[] }[];
  /** Other books by the authors this profile reads, not in any library (when books can be requested). */
  suggestedBooks: { work: string; title: string; author?: string | null; year?: number | null; cover?: string | null }[];
}

export const useMusicPicks = (library: string, genre = '', pick = 0, enabled = true) =>
  useQuery({ enabled, queryKey: ['music', 'picks', library, genre, pick], queryFn: ({ signal }) => api.get<MusicPicks>('/music/discover', { library, genre, pick: pick || undefined }, signal), staleTime: 5 * 60_000 });

export const useBookPicks = (library: string, kind = '', genre = '', pick = 0, enabled = true) =>
  useQuery({ enabled, queryKey: ['books', 'picks', library, kind, genre, pick], queryFn: ({ signal }) => api.get<BookPicks>('/books/discover', { library, kind, genre, pick: pick || undefined }, signal), staleTime: 5 * 60_000 });
