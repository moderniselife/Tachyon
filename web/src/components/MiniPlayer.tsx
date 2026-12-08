import { useEffect, useRef, useState } from 'react';
import { Link } from 'react-router-dom';
import { useLyrics } from '../api/media';
import { activeLine } from '../lib/lyrics';
import { mediaUrl } from '../api/client';
import { useMusicPlayer } from '../lib/musicPlayer';
import { fmtClock } from '../lib/format';
import { IconCast, IconChevronDown, IconClose, IconLyrics, IconMusic, IconNext, IconPause, IconPlay, IconPrev, IconQueue, IconRepeat, IconShuffle, IconTrash, IconUp } from './Icons';

function Cover({ src, size = 48 }: { src: string | null; size?: number }) {
  const url = src ? mediaUrl(src) : null;
  return (
    <span className="mp-cover" style={{ width: size, height: size }} aria-hidden="true">
      {url ? <img src={url} alt="" /> : <IconMusic size={Math.round(size / 2)} />}
    </span>
  );
}

function QueuePanel() {
  const p = useMusicPlayer();
  const { items, index } = p.queue;
  return (
    <section className="mp-panel" aria-label="Play queue">
      <header>
        <h2>Queue</h2>
        <span>{items.length} {items.length === 1 ? 'track' : 'tracks'}</span>
        <button type="button" className="btn focusable" onClick={p.shuffle} disabled={items.length - index < 3}><IconShuffle size={16} />Shuffle upcoming</button>
        <button type="button" className="btn focusable" onClick={p.clear}><IconTrash size={16} />Clear</button>
        <button type="button" className="mp-btn focusable" aria-label="Close queue" onClick={() => p.setPanelOpen(false)}><IconClose size={18} /></button>
      </header>
      <ol>
        {items.map((t, i) => (
          <li key={`${t.id}-${i}`} className={i === index ? 'is-current' : i < index ? 'is-played' : ''}>
            <button type="button" className="mp-row focusable" onClick={() => p.jump(i)} aria-current={i === index ? 'true' : undefined}>
              <Cover src={t.art} size={40} />
              <span className="mp-row-text"><strong>{t.title}</strong><span>{t.artist} · {t.album}</span></span>
              <span className="mp-row-time">{t.durationMs ? fmtClock(t.durationMs) : ''}</span>
            </button>
            <span className="mp-row-actions">
              <button type="button" className="mp-btn focusable" aria-label={`Move ${t.title} up`} disabled={i === 0} onClick={() => p.move(i, i - 1)}><IconUp size={16} /></button>
              <button type="button" className="mp-btn focusable" aria-label={`Move ${t.title} down`} disabled={i === items.length - 1} onClick={() => p.move(i, i + 1)}><IconChevronDown size={16} /></button>
              <button type="button" className="mp-btn focusable" aria-label={`Remove ${t.title}`} onClick={() => p.remove(i)}><IconClose size={16} /></button>
            </span>
          </li>
        ))}
      </ol>
    </section>
  );
}

function LyricsPanel({ onClose }: { onClose: () => void }) {
  const p = useMusicPlayer();
  const t = p.current;
  const { data, isLoading, isError } = useLyrics(t?.id ?? null);
  const lines = data?.synced ?? null;
  const at = lines ? activeLine(lines, p.position * 1000) : -1;
  const list = useRef<HTMLOListElement>(null);
  useEffect(() => {
    const el = list.current?.querySelector<HTMLElement>('.is-current');
    el?.scrollIntoView({ block: 'center', behavior: 'smooth' });
  }, [at]);
  const source = data?.source === 'lrclib' ? 'Lyrics from LRCLIB' : data?.source === 'sidecar' ? 'From a lyrics file' : data?.source === 'embedded' ? 'From the file’s tags' : '';
  return (
    <section className="mp-panel mp-lyrics" aria-label="Lyrics">
      <header>
        <h2>Lyrics</h2>
        <span>{source}</span>
        <button type="button" className="mp-btn focusable" aria-label="Close lyrics" onClick={onClose}><IconClose size={18} /></button>
      </header>
      {isLoading && <p className="empty">Looking for lyrics…</p>}
      {isError && <p className="empty" role="alert">Couldn’t load lyrics.</p>}
      {data && !lines && !data.plain && <p className="empty">{data.instrumental ? 'Instrumental' : 'No lyrics found for this track.'}</p>}
      {lines ? (
        <ol ref={list} className="lyrics-lines">
          {lines.map((l, i) => (
            <li key={`${l.ms}-${i}`} className={i === at ? 'is-current' : i < at ? 'is-past' : ''}>
              <button type="button" className="focusable" onClick={() => p.seek(l.ms / 1000)} aria-current={i === at ? 'true' : undefined}>{l.text || '♪'}</button>
            </li>
          ))}
        </ol>
      ) : data?.plain ? (
        <pre className="lyrics-plain">{data.plain}</pre>
      ) : null}
    </section>
  );
}

/** The persistent bottom bar: shown whenever the music queue is non-empty, on every page. */
export function MiniPlayer() {
  const p = useMusicPlayer();
  const [lyrics, setLyrics] = useState(false);
  const t = p.current;
  if (!t) return null;
  const dur = p.duration;
  const pct = dur > 0 ? Math.min(100, (p.position / dur) * 100) : 0;
  return (
    <>
      {p.panelOpen && !lyrics && <QueuePanel />}
      {lyrics && <LyricsPanel onClose={() => setLyrics(false)} />}
      <div className="miniplayer" role="region" aria-label="Music player">
        <div className="mp-now">
          <Cover src={t.art} />
          <div className="mp-text">
            <Link to={`/album/${t.albumId}`} className="mp-title focusable">{t.title}</Link>
            <Link to={`/artist/${t.artistId}`} className="mp-artist focusable">{t.artist}</Link>
            {p.casting && <span className="mp-casting" role="status">Casting to {p.castDevice ?? 'your device'}</span>}
          </div>
        </div>
        <div className="mp-center">
          <div className="mp-controls">
            <button type="button" className="mp-btn focusable" aria-label="Previous" onClick={p.prev}><IconPrev size={20} /></button>
            <button type="button" className="mp-play focusable" aria-label={p.playing ? 'Pause' : 'Play'} onClick={p.toggle}>{p.playing ? <IconPause size={22} /> : <IconPlay size={20} />}</button>
            <button type="button" className="mp-btn focusable" aria-label="Next" onClick={p.next}><IconNext size={20} /></button>
          </div>
          <div className="mp-seek">
            <span className="mp-time">{fmtClock(p.position * 1000)}</span>
            <input
              type="range" className="mp-range focusable" aria-label="Seek" min={0} max={Math.max(1, Math.round(dur))} step={1} value={Math.min(Math.round(p.position), Math.round(dur))}
              style={{ '--mp-pct': `${pct}%` } as React.CSSProperties} onChange={(e) => p.seek(Number(e.target.value))} disabled={!dur}
            />
            <span className="mp-time">{fmtClock(dur * 1000)}</span>
          </div>
        </div>
        <div className="mp-side">
          {p.error && <span className="mp-error" role="alert">{p.error}</span>}
          {p.castAvailable && (
            <button
              type="button"
              className={`mp-btn focusable ${p.casting ? 'is-casting' : ''}`}
              aria-label={p.casting ? `Stop casting to ${p.castDevice ?? 'device'}` : 'Cast'}
              aria-pressed={p.casting}
              title={p.casting ? `Casting to ${p.castDevice ?? 'device'}` : 'Cast to a device'}
              onClick={p.toggleCast}
            ><IconCast size={18} /></button>
          )}
          <button type="button" className="mp-btn focusable" aria-label={`Repeat: ${p.queue.repeat}`} aria-pressed={p.queue.repeat !== 'off'} onClick={p.cycleRepeat}>
            <IconRepeat size={18} />{p.queue.repeat === 'one' && <sup>1</sup>}
          </button>
          <button type="button" className="mp-btn focusable" aria-label="Queue" aria-pressed={p.panelOpen && !lyrics} onClick={() => { setLyrics(false); p.setPanelOpen(!p.panelOpen || lyrics); }}><IconQueue size={18} /></button>
          <button type="button" className="mp-btn focusable" aria-label="Lyrics" aria-pressed={lyrics} onClick={() => setLyrics(!lyrics)}><IconLyrics size={18} /></button>
        </div>
        <div className="mp-bar" aria-hidden="true"><i style={{ width: `${pct}%` }} /></div>
      </div>
    </>
  );
}
