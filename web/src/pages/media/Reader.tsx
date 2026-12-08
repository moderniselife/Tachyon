import { lazy, Suspense } from 'react';
import { useNavigate, useParams } from 'react-router-dom';
import { useBook } from '../../api/media';
import { mediaUrl } from '../../api/client';
import { IconBack } from '../../components/Icons';
import { usePageTitle } from '../../lib/usePageTitle';
import ComicReader from './ComicReader';

// epub.js is large; it is only fetched when an EPUB is opened.
const EpubReader = lazy(() => import('./EpubReader'));

/** Full-screen reader: EPUB (epub.js), comics (page images), PDF (the browser's own viewer). */
export default function Reader() {
  const { id = '' } = useParams();
  const navigate = useNavigate();
  const { data: book, isError } = useBook(id);
  usePageTitle(book?.title);
  const back = () => navigate(`/book/${id}`);

  if (isError) {
    return (
      <div className="player-msg" role="alert">
        <p>Couldn't open this book.</p>
        <button type="button" className="btn focusable" onClick={back}>Back</button>
      </div>
    );
  }
  if (!book) return <div className="reader"><div className="reader-msg">Opening…</div></div>;

  if (book.kind === 'comic') return <ComicReader book={book} onClose={back} />;
  if (book.format.toLowerCase() === 'pdf' && book.fileUrl) {
    return (
      <div className="reader">
        <div className="reader-bar">
          <button type="button" className="back-link focusable" onClick={back}><IconBack size={18} />Back</button>
          <span className="reader-title">{book.title}{book.author && <span>{book.author}</span>}</span>
          <a className="btn focusable" href={mediaUrl(book.fileUrl) ?? '#'} target="_blank" rel="noreferrer noopener">Open in new tab</a>
        </div>
        <div className="reader-body"><iframe className="reader-frame" title={book.title} src={mediaUrl(book.fileUrl) ?? undefined} /></div>
      </div>
    );
  }
  if (book.kind === 'audiobook') {
    navigate(`/listen/${id}`, { replace: true });
    return null;
  }
  return (
    <Suspense fallback={<div className="reader"><div className="reader-msg">Opening…</div></div>}>
      <EpubReader book={book} onClose={back} />
    </Suspense>
  );
}
