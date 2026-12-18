import type { AlbumCard, ArtistCard, BookCard, TitleCard } from '../api/types';
import { usePlayChips } from '../lib/searchActions';
import { useMusicPlayer } from '../lib/musicPlayer';
import { PosterPill } from './PosterPill';

/** "Play" on a film or show in the library: starts it (a show's next episode) without opening the page. */
export function TitlePlayChip({ item }: { item: Pick<TitleCard, 'id' | 'kind' | 'title'> }) {
  const play = usePlayChips();
  return <PosterPill pill="play" label={`Play ${item.title}`} onPress={() => void play.title(item)} />;
}

export function AlbumPlayChip({ album }: { album: Pick<AlbumCard, 'id' | 'title'> }) {
  const music = useMusicPlayer();
  return <PosterPill pill="play" label={`Play ${album.title}`} onPress={() => void music.play({ albumId: album.id })} />;
}

export function ArtistPlayChip({ artist }: { artist: Pick<ArtistCard, 'id' | 'name'> }) {
  const music = useMusicPlayer();
  return <PosterPill pill="play" label={`Play ${artist.name}`} onPress={() => void music.play({ artistId: artist.id })} />;
}

/** An audiobook starts where it left off; an e-book opens in the reader. */
export function BookPlayChip({ book }: { book: Pick<BookCard, 'id' | 'kind' | 'title'> }) {
  const play = usePlayChips();
  return <PosterPill pill="play" label={`${book.kind === 'audiobook' ? 'Listen to' : 'Read'} ${book.title}`} onPress={() => play.book(book)} />;
}
