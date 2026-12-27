import { useCallback, useEffect, useRef, useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { useQueryClient } from '@tanstack/react-query';
import { fetchTuneNext, rateTitle, useSaveTaste, useTaste, useTasteGenres, type TuneAnswer, type TuneCard } from '../api/taste';
import { usePreferences, useSetNoKids } from '../api/ai';
import { mediaUrl } from '../api/client';
import { IconBack } from '../components/Icons';
import { usePageTitle } from '../lib/usePageTitle';

type Feel = 'love' | 'avoid';

function Genres() {
  const taste = useTaste();
  const genres = useTasteGenres();
  const save = useSaveTaste();
  const prefs = usePreferences();
  const setNoKids = useSetNoKids();
  // shown at once; the server's answer replaces it
  const [mine, setMine] = useState<{ love: string[]; avoid: string[] } | null>(null);
  const picks = mine ?? taste.data?.genres;
  const feelOf = (id: string): Feel | undefined => (picks?.love.includes(id) ? 'love' : picks?.avoid.includes(id) ? 'avoid' : undefined);
  const cycle = (id: string) => {
    if (!picks) return;
    const was = feelOf(id);
    const next = {
      love: picks.love.filter((g) => g !== id).concat(was === undefined ? [id] : []),
      avoid: picks.avoid.filter((g) => g !== id).concat(was === 'love' ? [id] : []),
    };
    setMine(next);
    save.mutate({ genres: next }, { onError: () => setMine(null) });
  };
  // loved first, then avoided, then the rest, in the order they had when the page opened
  const order = useRef<string[] | null>(null);
  if (!order.current && genres.data && taste.data) {
    const rank = (id: string) => (feelOf(id) === 'love' ? 0 : feelOf(id) === 'avoid' ? 1 : 2);
    order.current = [...genres.data].sort((a, b) => rank(a.id) - rank(b.id)).map((g) => g.id);
  }
  return (
    <section className="tune-genres" aria-label="Genres">
      <p>Choose a genre to switch between love, avoid and neither.</p>
      <div className="chips">
        {order.current?.map((id) => {
          const g = genres.data?.find((x) => x.id === id);
          if (!g) return null;
          const feel = feelOf(id);
          return (
            <button key={id} type="button" className={`chip focusable tune-chip ${feel ? `is-${feel}` : ''}`} onClick={() => cycle(id)} aria-label={`${g.name}${feel === 'love' ? ', loved' : feel === 'avoid' ? ', avoided' : ''}`}>
              {feel === 'love' ? '♥ ' : feel === 'avoid' ? '✕ ' : ''}{g.name}
            </button>
          );
        })}
      </div>
      <label className="tune-kids">
        <input type="checkbox" className="focusable" checked={!!prefs.data?.noKids} disabled={!prefs.data || setNoKids.isPending} onChange={(e) => setNoKids.mutate(e.target.checked)} />
        Hide kids’ content
      </label>
      {save.isError && <p role="alert">Couldn’t save your genres. Try again.</p>}
    </section>
  );
}

function Trailer({ card }: { card: TuneCard }) {
  const [muted, setMuted] = useState(true);
  const frame = useRef<HTMLIFrameElement>(null);
  const backdrop = mediaUrl(card.art.backdrop, 1280);
  if (!card.trailerKey) return <div className="tune-media">{backdrop && <img src={backdrop} alt="" />}</div>;
  const toggle = () => {
    frame.current?.contentWindow?.postMessage(JSON.stringify({ event: 'command', func: muted ? 'unMute' : 'mute', args: [] }), 'https://www.youtube-nocookie.com');
    setMuted(!muted);
  };
  return (
    <div className="tune-media">
      <iframe ref={frame} title={`${card.title} trailer`} tabIndex={-1} allow="autoplay; encrypted-media" src={`https://www.youtube-nocookie.com/embed/${encodeURIComponent(card.trailerKey)}?autoplay=1&mute=1&playsinline=1&rel=0&enablejsapi=1`} />
      <button type="button" className="btn focusable tune-unmute" onClick={toggle}>{muted ? 'Unmute' : 'Mute'}</button>
    </div>
  );
}

const ANSWERS: [TuneAnswer, string][] = [['love', 'Love it'], ['like', 'Like it'], ['dislike', 'Not for me'], ['unseen', 'Haven’t seen it'], ['skip', 'Skip']];

function Cards() {
  const qc = useQueryClient();
  const [queue, setQueue] = useState<TuneCard[] | null>(null);
  const [failed, setFailed] = useState(false);
  const [saveFailed, setSaveFailed] = useState(false);
  const answered = useRef(new Set<string>());
  const loading = useRef(false);
  const more = useCallback(() => {
    if (loading.current) return;
    loading.current = true;
    setFailed(false);
    fetchTuneNext()
      .then(({ items }) => setQueue((q) => {
        const have = new Set((q ?? []).map((c) => c.id));
        return [...(q ?? []), ...items.filter((c) => !have.has(c.id) && !answered.current.has(c.id))];
      }))
      .catch(() => setFailed(true))
      .finally(() => { loading.current = false; });
  }, []);
  useEffect(more, [more]);
  const card = queue?.[0];

  // the next card shows at once; the answer saves behind it
  const answer = (a: TuneAnswer) => {
    if (!card) return;
    answered.current.add(card.id);
    const left = (queue ?? []).slice(1);
    setQueue(left);
    setSaveFailed(false);
    rateTitle(card.id, a)
      .then(() => {
        void qc.invalidateQueries({ queryKey: ['home'] });
        void qc.invalidateQueries({ queryKey: ['discover'] });
        if (left.length <= 3) more();
      })
      .catch(() => {
        answered.current.delete(card.id);
        setQueue((q) => [card, ...(q ?? [])]);
        setSaveFailed(true);
      });
  };
  // swipe right: like it; left: not for me; up: haven't seen it
  const from = useRef<{ x: number; y: number } | null>(null);
  const swiped = (x: number, y: number) => {
    const s = from.current;
    from.current = null;
    if (!s) return;
    const dx = x - s.x;
    const dy = y - s.y;
    if (Math.abs(dx) > 80 && Math.abs(dx) > 2 * Math.abs(dy)) answer(dx > 0 ? 'like' : 'dislike');
  };

  if (!card) {
    if (failed) return <p role="alert">Couldn’t load titles. <button type="button" className="btn focusable" onClick={more}>Try again</button></p>;
    return <p className="tune-done">{queue ? 'That’s all for now.' : 'Finding titles…'}</p>;
  }
  return (
    <article key={card.id} className="tune-card" onTouchStart={(e) => { from.current = { x: e.touches[0].clientX, y: e.touches[0].clientY }; }} onTouchEnd={(e) => swiped(e.changedTouches[0].clientX, e.changedTouches[0].clientY)}>
      <Trailer card={card} />
      <h2>{card.title}</h2>
      <p className="tune-meta">{[card.year, card.runtimeMin ? `${card.runtimeMin} min` : null, card.rating ? `★ ${card.rating.toFixed(1)}` : null].filter(Boolean).join(' · ')}</p>
      {card.overview && <p>{card.overview}</p>}
      <div className="chips">
        {ANSWERS.map(([a, label]) => <button key={a} type="button" className="btn focusable" onClick={() => answer(a)}>{label}</button>)}
      </div>
      {saveFailed && <p role="alert">Couldn’t save that answer. Try again.</p>}
    </article>
  );
}

/** "Tune your recommendations" (the heart next to the profile picture). */
export default function Tune() {
  const navigate = useNavigate();
  usePageTitle('Tune your recommendations');
  return (
    <div className="tune">
      <header>
        <button type="button" className="btn btn-icon focusable" aria-label="Back" onClick={() => (window.history.length > 1 ? navigate(-1) : navigate('/'))}><IconBack size={18} /></button>
        <h1>Tune your recommendations</h1>
      </header>
      <Genres />
      <Cards />
    </div>
  );
}
