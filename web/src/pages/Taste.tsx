import { useEffect, useMemo, useState } from 'react';
import { useNavigate, useSearchParams } from 'react-router-dom';
import { useSaveTaste, useTaste, useTasteCandidates, useTasteGenres, type GenreOption } from '../api/taste';
import type { TitleCard } from '../api/types';
import { mediaUrl } from '../api/client';
import { Art } from '../components/Art';
import { IconBack, IconCheck, IconChevronRight, IconClose, IconSearch } from '../components/Icons';
import { useAuth } from '../lib/auth';
import { usePlexWatchStatus } from '../api/plexWatch';
import { PlexLink } from '../components/PlexLink';
import { usePageTitle } from '../lib/usePageTitle';

type Step = 'welcome' | 'plex' | 'genres' | 'titles' | 'done';
type Feel = 'love' | 'avoid';

function Steps({ n }: { n: 1 | 2 }) {
  return (
    <div className="taste-steps" aria-label={`Step ${n} of 2`}>
      <i className={n === 1 ? 'on' : 'done'} /><i className={n === 2 ? 'on' : ''} />
      <span>Step {n} of 2</span>
    </div>
  );
}

function GenreTile({ g, feel, onTap }: { g: GenreOption; feel: Feel | undefined; onTap: () => void }) {
  const art = mediaUrl(g.art, 640);
  const label = `${g.name}${feel === 'love' ? ', loved' : feel === 'avoid' ? ', not for me' : ''}`;
  return (
    <button type="button" className={`taste-tile focusable ${feel ? `is-${feel}` : ''}`} onClick={onTap} aria-label={label}>
      {art && <img src={art} alt="" loading="lazy" />}
      <span>{g.name}</span>
      {feel === 'love' && <b aria-hidden="true"><IconCheck size={16} /></b>}
      {feel === 'avoid' && <b aria-hidden="true"><IconClose size={14} /></b>}
    </button>
  );
}

function PickPoster({ t, on, onTap }: { t: TitleCard; on: boolean; onTap: () => void }) {
  return (
    <button type="button" className={`taste-poster focusable ${on ? 'is-on' : ''}`} onClick={onTap} aria-pressed={on} aria-label={t.title}>
      <Art art={t.art} variant="poster" title={t.title} className="card-art" titleClassName="card-art-title" width={300} />
      {on && <b aria-hidden="true"><IconCheck size={16} /></b>}
      <span className="taste-poster-name">{t.title}</span>
    </button>
  );
}

/** First-run taste onboarding, asked once per profile (on whichever device opens first); also Settings › Your taste. */
export default function Taste() {
  const navigate = useNavigate();
  const [params] = useSearchParams();
  const editing = params.has('edit');
  const { profile } = useAuth();
  const taste = useTaste();
  const genres = useTasteGenres();
  const save = useSaveTaste();
  const plex = usePlexWatchStatus(!editing);
  const [plexUser, setPlexUser] = useState<string | null>(null);
  const [step, setStep] = useState<Step>(editing ? 'genres' : 'welcome');
  const [feel, setFeel] = useState<Record<string, Feel>>({});
  const [picked, setPicked] = useState<Map<string, TitleCard>>(new Map());
  const [kind, setKind] = useState<'show' | 'movie'>('show');
  const [query, setQuery] = useState('');
  const [debounced, setDebounced] = useState('');
  const candidates = useTasteCandidates(kind, debounced.trim());
  const name = profile?.name ?? 'you';
  usePageTitle('Your taste');

  // Start from what the profile already told us (editing, or picks made on another device).
  const [seeded, setSeeded] = useState(false);
  useEffect(() => {
    if (seeded || !taste.data) return;
    const f: Record<string, Feel> = {};
    taste.data.genres.love.forEach((g) => (f[g] = 'love'));
    taste.data.genres.avoid.forEach((g) => (f[g] = 'avoid'));
    setFeel(f);
    setPicked(new Map(taste.data.titles.map((t) => [t.id, t])));
    setSeeded(true);
  }, [taste.data, seeded]);
  useEffect(() => {
    const t = setTimeout(() => setDebounced(query), 300);
    return () => clearTimeout(t);
  }, [query]);

  const loved = Object.values(feel).filter((f) => f === 'love').length;
  const avoided = Object.values(feel).filter((f) => f === 'avoid').length;
  const tap = (id: string) => setFeel((m) => {
    const next = { ...m };
    if (!m[id]) next[id] = 'love';
    else if (m[id] === 'love') next[id] = 'avoid';
    else delete next[id];
    return next;
  });
  const toggle = (t: TitleCard) => setPicked((m) => {
    const next = new Map(m);
    if (next.has(t.id)) next.delete(t.id);
    else next.set(t.id, t);
    return next;
  });
  const ambient = useMemo(() => {
    const first = [...picked.values()][0];
    return mediaUrl(first?.art.backdrop ?? genres.data?.find((g) => feel[g.id] === 'love')?.art ?? genres.data?.[0]?.art ?? null, 1280);
  }, [picked, feel, genres.data]);

  const skip = () => save.mutate({ skip: true }, { onSuccess: () => navigate('/', { replace: true }) });
  const finish = () =>
    save.mutate(
      {
        genres: { love: Object.keys(feel).filter((g) => feel[g] === 'love'), avoid: Object.keys(feel).filter((g) => feel[g] === 'avoid') },
        titles: [...picked.keys()],
        done: true,
      },
      { onSuccess: () => setStep('done') },
    );

  return (
    <div className="taste">
      <div className="taste-ambient" aria-hidden="true">{ambient && <img src={ambient} alt="" />}</div>
      {step === 'welcome' && (
        <div className="taste-welcome">
          <div className="taste-wall" aria-hidden="true">
            {[0, 1, 2].map((c) => (
              <div key={c} className="taste-wall-col">
                {(candidates.data?.items ?? []).filter((_, i) => i % 3 === c).slice(0, 5).map((t) => <Art key={t.id} art={t.art} variant="poster" title={t.title} className="taste-wall-art" titleClassName="card-art-title" width={300} />)}
              </div>
            ))}
          </div>
          <div className="taste-top"><span className="taste-brand">Tachyon</span><button type="button" className="btn btn-ghost focusable" onClick={skip}>Skip for now</button></div>
          <main className="taste-welcome-main">
            <p className="taste-who">Setting up <strong>{name}’s</strong> profile</p>
            <h1>Tell us what you love, {name}.</h1>
            <p className="taste-lede">Pick a few genres, shows and movies. Search turns into a Discover page built around them, on every device this profile signs in to.</p>
            <div className="taste-actions">
              <button type="button" className="btn btn-primary btn-lg focusable" onClick={() => setStep(plex.data && !plex.data.linked ? 'plex' : 'genres')} autoFocus>Start<IconChevronRight size={18} /></button>
              <button type="button" className="btn btn-lg focusable" onClick={skip}>Skip for now</button>
            </div>
            <p className="taste-foot">Change your picks any time in Settings › Your taste. Other profiles on this account get their own.</p>
          </main>
        </div>
      )}

      {step === 'plex' && (
        <div className="taste-welcome">
          <div className="taste-wall" aria-hidden="true">
            {[0, 1, 2].map((c) => (
              <div key={c} className="taste-wall-col">
                {(candidates.data?.items ?? []).filter((_, i) => i % 3 === (c + 1) % 3).slice(0, 5).map((t) => <Art key={t.id} art={t.art} variant="poster" title={t.title} className="taste-wall-art" titleClassName="card-art-title" width={300} />)}
              </div>
            ))}
          </div>
          <div className="taste-top"><span className="taste-brand">Tachyon</span><button type="button" className="btn btn-ghost focusable" onClick={() => setStep('genres')}>Not now</button></div>
          <main className="taste-welcome-main">
            <p className="taste-who">Setting up <strong>{name}’s</strong> profile</p>
            {plexUser === null ? (
              <>
                <h1>Watched on Plex before?</h1>
                <p className="taste-lede">Link your Plex account and Tachyon brings in what you’ve watched and where you’re up to, from Plex and every Plex server you can still reach. What you finish here gets marked watched on Plex too.</p>
                <div className="taste-actions">
                  <PlexLink primary autoFocus label="Link Plex" onLinked={(u) => setPlexUser(u ?? '')} />
                  <button type="button" className="btn btn-lg focusable" onClick={() => setStep('genres')}>Not now</button>
                </div>
                <p className="taste-foot">You can link or unlink it any time in Settings › Plex watch history.</p>
              </>
            ) : (
              <>
                <h1>Linked{plexUser ? ` as ${plexUser}` : ''}.</h1>
                <p className="taste-lede">Your Plex history is coming in now. It carries on in the background, so keep going.</p>
                <div className="taste-actions">
                  <button type="button" className="btn btn-primary btn-lg focusable" onClick={() => setStep('genres')} autoFocus>Continue<IconChevronRight size={18} /></button>
                </div>
              </>
            )}
          </main>
        </div>
      )}

      {step === 'genres' && (
        <div className="taste-step">
          <header className="taste-head">
            <button type="button" className="btn btn-icon focusable" aria-label="Back" onClick={() => (editing ? navigate(-1) : setStep('welcome'))}><IconBack size={18} /></button>
            <Steps n={1} />
            {!editing && <button type="button" className="btn btn-ghost focusable taste-skip" onClick={skip}>Skip for now</button>}
          </header>
          <h1>What are you in the mood for?</h1>
          <p className="taste-lede">Tap once if you love it. Tap again if it’s not for you, and we’ll keep it out of the way.</p>
          <div className="taste-tiles">
            {(genres.data ?? []).map((g) => <GenreTile key={g.id} g={g} feel={feel[g.id]} onTap={() => tap(g.id)} />)}
            {!genres.data && Array.from({ length: 12 }, (_, i) => <div key={i} className="taste-tile is-skeleton" />)}
          </div>
          <div className="taste-bar">
            <div className="taste-bar-text">
              <strong>{loved} loved{avoided ? ` · ${avoided} not for me` : ''}</strong>
              <span>{loved >= 3 ? 'Nice. Add more or carry on.' : `Pick ${3 - loved} more to carry on`}</span>
            </div>
            <button type="button" className="btn btn-primary focusable" disabled={loved < 3} onClick={() => setStep('titles')}>Continue<IconChevronRight size={18} /></button>
          </div>
        </div>
      )}

      {step === 'titles' && (
        <div className="taste-step">
          <header className="taste-head">
            <button type="button" className="btn btn-icon focusable" aria-label="Back" onClick={() => setStep('genres')}><IconBack size={18} /></button>
            <Steps n={2} />
            {!editing && <button type="button" className="btn btn-ghost focusable taste-skip" onClick={skip}>Skip for now</button>}
          </header>
          <div className="taste-titles-head">
            <h1>{kind === 'show' ? 'Shows you’ve loved' : 'Movies you’ve loved'}</h1>
            <div className="taste-tabs" role="tablist" aria-label="Shows or movies">
              <button type="button" role="tab" aria-selected={kind === 'show'} className={`chip focusable ${kind === 'show' ? 'is-on' : ''}`} onClick={() => setKind('show')}>Shows</button>
              <button type="button" role="tab" aria-selected={kind === 'movie'} className={`chip focusable ${kind === 'movie' ? 'is-on' : ''}`} onClick={() => setKind('movie')}>Movies</button>
            </div>
          </div>
          <p className="taste-lede">Pick any you’ve enjoyed. Three is enough to start.</p>
          <label className="searchbox taste-search">
            <IconSearch size={18} />
            <span className="sr-only">{kind === 'show' ? 'Find a show you love' : 'Find a movie you love'}</span>
            <input type="search" value={query} onChange={(e) => setQuery(e.target.value)} placeholder={kind === 'show' ? 'Find a show you love' : 'Find a movie you love'} autoComplete="off" />
          </label>
          <div className="taste-posters" aria-busy={candidates.isFetching}>
            {(candidates.data?.items ?? []).map((t) => <PickPoster key={t.id} t={t} on={picked.has(t.id)} onTap={() => toggle(t)} />)}
            {!candidates.data && Array.from({ length: 12 }, (_, i) => <div key={i} className="taste-poster is-skeleton" />)}
          </div>
          {candidates.data && candidates.data.items.length === 0 && <p className="empty">Nothing in your library matches “{debounced}”.</p>}
          <div className="taste-bar">
            <div className="taste-strip" aria-hidden="true">
              {[...picked.values()].slice(0, 6).map((t) => <Art key={t.id} art={t.art} variant="poster" showTitle={false} className="taste-strip-art" width={120} />)}
            </div>
            <div className="taste-bar-text">
              <strong>{picked.size} {picked.size === 1 ? 'title' : 'titles'} picked</strong>
              <span>Shows and movies count together</span>
            </div>
            <button type="button" className="btn btn-primary focusable" disabled={picked.size < 3 || save.isPending} onClick={finish}>{save.isPending ? 'Saving…' : 'Finish'}<IconChevronRight size={18} /></button>
          </div>
          {save.isError && <p className="empty" role="alert">Couldn’t save your picks. Try again.</p>}
        </div>
      )}

      {step === 'done' && (
        <div className="taste-done">
          <div className="taste-done-mark" aria-hidden="true"><IconCheck size={28} /></div>
          <h1>You’re set, {name}.</h1>
          <p className="taste-lede">Discover is built from these now. It keeps learning as you watch: finishing a show counts for more than trying an episode.</p>
          <div className="taste-actions">
            <button type="button" className="btn btn-primary btn-lg focusable" onClick={() => navigate('/search', { replace: true })} autoFocus>Open Discover<IconChevronRight size={18} /></button>
            <button type="button" className="btn btn-lg focusable" onClick={() => setStep('titles')}>Change picks</button>
          </div>
        </div>
      )}
    </div>
  );
}
