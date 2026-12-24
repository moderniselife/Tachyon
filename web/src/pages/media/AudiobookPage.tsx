import { useCallback, useEffect, useRef, useState } from 'react';
import { Link, useNavigate, useParams, useSearchParams } from 'react-router-dom';
import { mediaUrl } from '../../api/client';
import { useBook, useSaveProgress } from '../../api/media';
import { Art } from '../../components/Art';
import { ShareButton } from '../../components/ShareButton';
import { IconBack, IconNext, IconPause, IconPlay, IconPrev } from '../../components/Icons';
import { chapterAt, partAt, totalMs } from '../../lib/audiobook';
import { fmtClock } from '../../lib/format';
import { useMusicPlayer } from '../../lib/musicPlayer';
import { usePageTitle } from '../../lib/usePageTitle';

const SPEEDS = [0.75, 1, 1.25, 1.5, 1.75, 2];

/** One <audio> element walks through the parts; the timeline, chapters and saved position are global. */
export default function AudiobookPage() {
  const { id = '' } = useParams();
  const [params] = useSearchParams();
  const navigate = useNavigate();
  const { data: book, isError } = useBook(id);
  const save = useSaveProgress(id);
  const music = useMusicPlayer();
  const audio = useRef<HTMLAudioElement>(null);
  const partIdx = useRef(0);
  const pendingSeek = useRef<number | null>(null);
  const started = useRef(false);
  const [pos, setPos] = useState(0);
  const [playing, setPlaying] = useState(false);
  const [speed, setSpeed] = useState(1);
  usePageTitle(book?.title);

  const parts = book?.parts;
  const total = book ? totalMs(book.parts, book.durationMs) : 0;

  const seekTo = useCallback((ms: number, play: boolean) => {
    const a = audio.current;
    if (!a || !parts) return;
    const hit = partAt(parts, Math.max(0, ms));
    if (!hit) return;
    setPos(Math.max(0, ms));
    if (hit.part.index !== partIdx.current || !a.src) {
      partIdx.current = hit.part.index;
      pendingSeek.current = hit.offsetMs / 1000;
      a.src = mediaUrl(hit.part.url) ?? hit.part.url;
      a.playbackRate = speed;
      a.load();
    } else {
      a.currentTime = hit.offsetMs / 1000;
    }
    if (play) void a.play().catch(() => undefined);
  }, [parts, speed]);

  // first load: resume where this profile stopped (or at ?t=)
  useEffect(() => {
    if (!book || started.current) return;
    started.current = true;
    const t = Number(params.get('t'));
    const resume = Number(book.resume?.position ?? 0);
    const from = Number.isFinite(t) && params.get('t') ? t : book.resume && !book.resume.finished && Number.isFinite(resume) ? resume : 0;
    music.pause();
    seekTo(from, !!params.get('t'));
  }, [book, params, seekTo, music]);

  // save every 10 s while playing, and when leaving
  const latest = useRef({ pos: 0, total: 0 });
  latest.current = { pos, total };
  const saveNow = useCallback(() => {
    const { pos: p, total: t } = latest.current;
    if (!t) return;
    const percent = Math.min(1, p / t);
    save.mutate({ position: String(Math.round(p)), percent, finished: percent > 0.985 });
  }, []); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    if (!playing) return;
    const t = window.setInterval(saveNow, 10_000);
    return () => window.clearInterval(t);
  }, [playing, saveNow]);
  useEffect(() => () => { if (started.current && latest.current.pos > 0) saveNow(); }, []); // eslint-disable-line react-hooks/exhaustive-deps

  const onTime = () => {
    const a = audio.current;
    if (!a || !parts) return;
    const part = parts[partIdx.current];
    if (part) setPos(part.startMs + a.currentTime * 1000);
  };
  const onEnded = () => {
    if (!parts) return;
    const nextPart = parts[partIdx.current + 1];
    if (nextPart) seekTo(nextPart.startMs, true);
    else {
      setPlaying(false);
      save.mutate({ position: String(total), percent: 1, finished: true });
    }
  };

  if (isError) return <div className="page-error" role="alert"><p>Couldn't load this audiobook.</p></div>;
  if (!book) return <div className="skel" style={{ height: 240, maxWidth: 720 }} />;

  const chapter = chapterAt(book.chapters, pos);
  const toggle = () => {
    const a = audio.current;
    if (!a) return;
    if (!a.src) seekTo(pos, true);
    else if (a.paused) { music.pause(); void a.play().catch(() => undefined); } else a.pause();
  };
  const jumpChapter = (dir: 1 | -1) => {
    const cur = chapter?.index ?? -1;
    const target = book.chapters[cur + dir];
    if (target) seekTo(target.startMs, playing);
  };
  const setRate = (r: number) => {
    setSpeed(r);
    if (audio.current) audio.current.playbackRate = r;
  };

  return (
    <div className="book-page">
      <button type="button" className="back-link focusable" onClick={() => navigate(`/book/${id}`)}><IconBack size={18} />Back to book</button>
      <div className="book-head">
        <Art art={book.art} variant="poster" title={book.title} className="book-cover" titleClassName="tp-poster-title" width={780} />
        <div className="book-info">
          <h1>{book.title}</h1>
          <p className="album-sub">{book.author}</p>
          <div className="tp-actions"><ShareButton kind="audiobook" id={book.id} name={book.title} iconOnly={false} /></div>
          <div className="abp" role="region" aria-label="Audiobook player">
            <div className="abp-now"><strong>{chapter?.title ?? book.title}</strong><span>{fmtClock(pos)} of {fmtClock(total)}</span></div>
            <div className="mp-seek">
              <span className="mp-time">{fmtClock(pos)}</span>
              <input
                type="range" className="mp-range focusable" aria-label="Seek" min={0} max={Math.max(1, Math.round(total / 1000))} step={5} value={Math.round(pos / 1000)}
                style={{ '--mp-pct': `${total ? (pos / total) * 100 : 0}%` } as React.CSSProperties} onChange={(e) => seekTo(Number(e.target.value) * 1000, playing)}
              />
              <span className="mp-time">−{fmtClock(Math.max(0, total - pos))}</span>
            </div>
            <div className="abp-controls">
              <button type="button" className="mp-btn focusable" aria-label="Previous chapter" onClick={() => jumpChapter(-1)} disabled={!chapter || chapter.index === 0}><IconPrev size={20} /></button>
              <button type="button" className="mp-btn focusable" aria-label="Back 30 seconds" onClick={() => seekTo(pos - 30_000, playing)}>−30s</button>
              <button type="button" className="mp-play focusable" aria-label={playing ? 'Pause' : 'Play'} onClick={toggle}>{playing ? <IconPause size={22} /> : <IconPlay size={20} />}</button>
              <button type="button" className="mp-btn focusable" aria-label="Forward 30 seconds" onClick={() => seekTo(pos + 30_000, playing)}>+30s</button>
              <button type="button" className="mp-btn focusable" aria-label="Next chapter" onClick={() => jumpChapter(1)} disabled={!chapter || chapter.index >= book.chapters.length - 1}><IconNext size={20} /></button>
              <span className="pl-spacer" style={{ flex: 1 }} />
              <div className="season-pills" role="group" aria-label="Speed">
                {SPEEDS.map((s) => <button key={s} type="button" className={`pill focusable ${s === speed ? 'is-on' : ''}`} aria-pressed={s === speed} onClick={() => setRate(s)}>{s}×</button>)}
              </div>
            </div>
            <audio
              ref={audio} preload="metadata"
              onTimeUpdate={onTime} onEnded={onEnded} onPlay={() => setPlaying(true)} onPause={() => { setPlaying(false); saveNow(); }}
              onLoadedMetadata={() => { const a = audio.current; if (a && pendingSeek.current != null) { a.currentTime = pendingSeek.current; pendingSeek.current = null; a.playbackRate = speed; } }}
            />
          </div>
          {book.chapters.length > 0 && (
            <ul className="chapters" aria-label="Chapters">
              {book.chapters.map((c) => (
                <li key={c.index}>
                  <button type="button" className={`chapter focusable ${chapter?.index === c.index ? 'is-current' : ''}`} onClick={() => seekTo(c.startMs, true)}><span>{c.title}</span><span>{fmtClock(c.startMs)}</span></button>
                </li>
              ))}
            </ul>
          )}
          <Link to={`/book/${id}`} className="set-note">Details</Link>
        </div>
      </div>
    </div>
  );
}
