import { Link } from 'react-router-dom';
import type { AlbumCard, ArtistCard, BookCard } from '../../api/types';
import { Art } from '../../components/Art';
import { IconCheck } from '../../components/Icons';
import { AlbumPlayChip, ArtistPlayChip, BookPlayChip } from '../../components/PlayChips';
import { Skel } from '../../components/Skeleton';

export function AlbumTile({ album, showArtist = true, pill = false }: { album: AlbumCard; showArtist?: boolean; pill?: boolean }) {
  return (
    <Link to={`/album/${album.id}`} className="card card-poster card-square has-caption" aria-label={`${album.title}, ${album.artist}${pill ? ', in the library' : ''}`}>
      <Art art={album.art} variant="poster" title={album.title} className="card-art" titleClassName="card-art-title" width={360}>
        {pill && <AlbumPlayChip album={album} />}
      </Art>
      <span className="card-name">{album.title}</span>
      <span className="card-sub">{showArtist ? `${album.artist}${album.year ? ` · ${album.year}` : ''}` : album.meta}</span>
    </Link>
  );
}

export function ArtistTile({ artist, pill = false }: { artist: ArtistCard; pill?: boolean }) {
  return (
    <Link to={`/artist/${artist.id}`} className="card card-poster card-square card-artist has-caption" aria-label={pill ? `${artist.name}, in the library` : artist.name}>
      <Art art={artist.art} variant="poster" title={artist.name} className="card-art" titleClassName="card-art-title" width={360}>
        {pill && <ArtistPlayChip artist={artist} />}
      </Art>
      <span className="card-name">{artist.name}</span>
      <span className="card-sub">{artist.meta}</span>
    </Link>
  );
}

const KIND_LABEL = { ebook: 'EPUB', comic: 'COMIC', audiobook: 'AUDIO' } as const;

export function BookTile({ book, pill = false }: { book: BookCard; pill?: boolean }) {
  const to = `/book/${book.id}`;
  const label = book.format.toUpperCase() === 'PDF' ? 'PDF' : KIND_LABEL[book.kind];
  return (
    <Link to={to} className="card card-poster card-book has-caption" aria-label={`${book.title}${book.author ? `, ${book.author}` : ''}${book.finished ? ', finished' : ''}${pill ? ', in the library' : ''}`}>
      <Art art={book.art} variant="poster" title={book.title} className="card-art" titleClassName="card-art-title" width={360}>
        <span className="card-badge-static">{label}</span>
        {pill && <BookPlayChip book={book} />}
        {book.finished && <span className="tick" aria-hidden="true"><IconCheck size={14} /></span>}
        {!book.finished && book.progress != null && book.progress > 0 && (
          <div className="pbar" aria-hidden="true"><i style={{ width: `${Math.round(book.progress * 100)}%` }} /></div>
        )}
      </Art>
      <span className="card-name">{book.title}</span>
      <span className="card-sub">{book.author ?? book.meta}</span>
    </Link>
  );
}

export function SquareSkeleton() {
  return (
    <div className="card card-poster card-square has-caption" aria-hidden="true">
      <Skel className="card-art" />
      <Skel className="card-sk-name" />
      <Skel className="card-sk-sub" />
    </div>
  );
}
