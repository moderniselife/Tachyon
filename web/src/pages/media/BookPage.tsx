import { Link, useNavigate, useParams } from 'react-router-dom';
import { useBook } from '../../api/media';
import { mediaUrl } from '../../api/client';
import { Art } from '../../components/Art';
import { ShareButton } from '../../components/ShareButton';
import { RichText } from '../../components/RichText';
import { IconBack, IconBook, IconHeadphones } from '../../components/Icons';
import { fmtClock, fmtDuration } from '../../lib/format';
import { usePageTitle } from '../../lib/usePageTitle';

export default function BookPage() {
  const { id = '' } = useParams();
  const navigate = useNavigate();
  const { data: book, isError, refetch } = useBook(id);
  usePageTitle(book?.title);
  if (isError) {
    return (
      <div className="page-error" role="alert">
        <p>Couldn't load this book.</p>
        <button type="button" className="btn focusable" onClick={() => void refetch()}>Try again</button>
      </div>
    );
  }
  if (!book) return <div className="book-head"><div className="skel book-cover" /><div className="book-info"><div className="skel" style={{ height: 48, width: '60%' }} /></div></div>;

  const audio = book.kind === 'audiobook';
  const pdf = book.format.toLowerCase() === 'pdf';
  const pct = Math.round((book.resume?.percent ?? book.progress ?? 0) * 100);
  const started = pct > 0 && !book.finished;
  const meta = [book.author, book.series ? `${book.series}${book.seriesIndex ? ` #${book.seriesIndex}` : ''}` : null, book.year, book.format.toUpperCase(), book.pages ? `${book.pages} pages` : null, audio ? fmtDuration(book.durationMs) : null, book.language]
    .filter(Boolean).join(' · ');
  return (
    <div className="book-page">
      <button type="button" className="back-link focusable" onClick={() => navigate(-1)}><IconBack size={18} />Back</button>
      <div className="book-head">
        <Art art={book.art} variant="poster" title={book.title} className="book-cover" titleClassName="tp-poster-title" width={780} />
        <div className="book-info">
          <h1>{book.title}</h1>
          <p className="album-sub">{meta}</p>
          <div className="tp-actions">
            {audio ? (
              <Link to={`/listen/${book.id}`} className="btn btn-primary focusable"><IconHeadphones size={16} />{started ? `Resume at ${fmtClock(Number(book.resume?.position ?? 0))}` : 'Listen'}</Link>
            ) : pdf ? (
              <>
                <Link to={`/read/${book.id}`} className="btn btn-primary focusable"><IconBook size={16} />Read</Link>
                {book.fileUrl && <a className="btn focusable" href={mediaUrl(book.fileUrl) ?? '#'} target="_blank" rel="noreferrer noopener">Open in new tab</a>}
              </>
            ) : (
              <Link to={`/read/${book.id}`} className="btn btn-primary focusable"><IconBook size={16} />{started ? `Continue (${pct}%)` : 'Read'}</Link>
            )}
            <ShareButton kind={audio ? 'audiobook' : 'book'} id={book.id} name={book.title} iconOnly={false} />
            {book.finished && <span className="tag">Finished</span>}
            {started && !audio && <span className="tag">{pct}% read</span>}
          </div>
          <RichText blocks={book.descriptionRich} fallback={book.description} className="book-desc" />
          <div className="tp-meta">
            {book.publisher && <span>Publisher: {book.publisher}</span>}
            {book.isbn && <span>ISBN: {book.isbn}</span>}
          </div>
          {audio && book.chapters.length > 0 && (
            <>
              <h2 className="section-title" style={{ margin: '8px 0 0' }}>Chapters</h2>
              <ul className="chapters">
                {book.chapters.map((c) => (
                  <li key={c.index}>
                    <Link to={`/listen/${book.id}?t=${c.startMs}`} className="chapter focusable"><span>{c.title}</span><span>{fmtClock(c.startMs)}</span></Link>
                  </li>
                ))}
              </ul>
            </>
          )}
        </div>
      </div>
    </div>
  );
}
