import { useEffect, useState, type FormEvent } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import type { ApiError } from '../api/client';
import { useForgetYouTube, useNotInterested, useYouTubeFeed, useYouTubeHome, useYouTubeSearch, useYouTubeStatus, type YtFeed, type YtSection } from '../api/youtube';
import { Row } from '../components/Cards';
import { IconSearch } from '../components/Icons';
import { YouTubeSignIn, YtCard, YtGrid, YtGridSkeleton } from '../components/YouTube';
import { StopNotice } from '../components/StopNotice';
import { usePageTitle } from '../lib/usePageTitle';

const FEEDS: { id: 'home' | YtFeed; label: string; signIn?: boolean }[] = [
  { id: 'home', label: 'Home' },
  { id: 'subscriptions', label: 'Subscriptions', signIn: true },
  { id: 'watch-later', label: 'Watch later', signIn: true },
  { id: 'liked', label: 'Liked', signIn: true },
  { id: 'history', label: 'History', signIn: true },
];

/** An error from YouTube, with a way to fix the sign-in when that's the trouble. */
function Trouble({ message, code }: { message: string; code?: string }) {
  return (
    <div className="yt-trouble" role="alert">
      <p>{message}</p>
      {(code === 'youtube_signed_out' || code === 'youtube_sign_in') && <Link to="/settings#youtube" className="btn focusable">Sign in to YouTube</Link>}
    </div>
  );
}

function SectionGrid({ section, limit, more }: { section: YtSection; limit?: number; more?: () => void }) {
  if (section.error) return <Trouble message={section.error} code={section.code} />;
  const items = limit ? section.items.slice(0, limit) : section.items;
  return (
    <>
      <YtGrid items={items} />
      {more && limit && section.items.length > limit && (
        <div className="yt-more"><button type="button" className="btn focusable" onClick={more}>Show all</button></div>
      )}
    </>
  );
}

function HomeView({ setFeed }: { setFeed: (f: YtFeed) => void }) {
  const home = useYouTubeHome(true);
  const forget = useForgetYouTube();
  const notInterested = useNotInterested();
  if (home.isLoading) return <YtGridSkeleton />;
  if (home.error) {
    const e = home.error as ApiError;
    return <Trouble message={e.message} code={e.code} />;
  }
  const d = home.data!;
  return (
    <>
      {d.continue.length > 0 && (
        <Row title="Continue watching" id="yt-continue">
          {d.continue.map((v) => (
            <div key={v.id} className="yt-cont">
              <YtCard item={v} />
              <button type="button" className="yt-forget focusable" aria-label={`Remove ${v.title} from Continue watching`} onClick={() => forget.mutate(v.id)}>✕</button>
            </div>
          ))}
        </Row>
      )}
      {d.account && (
        <section className="yt-sec" aria-labelledby="yt-subs">
          <h2 id="yt-subs" className="row-title">Subscriptions</h2>
          <SectionGrid section={d.subscriptions} limit={12} more={() => setFeed('subscriptions')} />
        </section>
      )}
      <section className="yt-sec" aria-labelledby="yt-rec">
        <h2 id="yt-rec" className="row-title">Recommended</h2>
        {d.recommendedBy === 'tachyon' && <p className="yt-note">Picked by Tachyon from what you watch here and your taste. The more you watch, the better it gets.</p>}
        {d.recommended.items.length === 0 ? (
          <p className="yt-empty">Nothing to recommend yet. Search for something to watch.</p>
        ) : (
          <div className="yt-grid">
            {d.recommended.items.slice(0, 40).map((v) => (
              <div key={v.id} className="yt-cont">
                <YtCard item={v} />
                <div className="yt-card-acts">
                  <button type="button" className="yt-forget focusable" title="Not interested" aria-label={`Not interested in ${v.title}`} onClick={() => notInterested.mutate({ videoId: v.id })}>✕</button>
                  {v.channelId && <button type="button" className="yt-forget yt-forget-ch focusable" title={`Don't recommend ${v.channel ?? 'this channel'}`} aria-label={`Don't recommend ${v.channel ?? 'this channel'}`} onClick={() => notInterested.mutate({ channelId: v.channelId! })}>⊘</button>}
                </div>
              </div>
            ))}
          </div>
        )}
      </section>
    </>
  );
}

function FeedView({ feed }: { feed: YtFeed }) {
  const q = useYouTubeFeed(feed, true);
  if (q.isLoading) return <YtGridSkeleton />;
  if (q.error) {
    const e = q.error as ApiError;
    return <Trouble message={e.message} code={e.code} />;
  }
  return <YtGrid items={q.data?.items ?? []} empty={feed === 'watch-later' ? 'Nothing saved to Watch later.' : 'Nothing here yet.'} />;
}

function SearchView({ q }: { q: string }) {
  const r = useYouTubeSearch(q);
  if (r.isLoading) return <YtGridSkeleton />;
  if (r.error) {
    const e = r.error as ApiError;
    return <Trouble message={e.message} code={e.code} />;
  }
  return (
    <div aria-busy={r.isFetching}>
      <YtGrid items={r.data?.items ?? []} empty={`No YouTube videos found for “${q}”.`} />
    </div>
  );
}

export default function YouTube() {
  const status = useYouTubeStatus();
  const [params, setParams] = useSearchParams();
  const q = params.get('q') ?? '';
  const feed = (params.get('feed') ?? 'home') as 'home' | YtFeed;
  const [text, setText] = useState(q);
  useEffect(() => setText(q), [q]);
  usePageTitle(q ? `${q} · YouTube` : 'YouTube');
  const s = status.data;

  const setFeed = (f: 'home' | YtFeed) => {
    const next = new URLSearchParams();
    if (f !== 'home') next.set('feed', f);
    setParams(next);
    window.scrollTo(0, 0);
  };
  const search = (e: FormEvent) => {
    e.preventDefault();
    const v = text.trim();
    const next = new URLSearchParams();
    if (v) next.set('q', v);
    setParams(next);
  };

  let body;
  if (status.isLoading) body = <YtGridSkeleton />;
  else if (!s || !s.enabled) body = <p className="empty">YouTube isn't turned on for this server.</p>;
  else if (s.restricted) body = <p className="empty">YouTube isn't available on this profile.</p>;
  else if (!s.available)
    body = (
      <section className="yt-gate set-section" aria-labelledby="yt-gate">
        <h2 id="yt-gate">Sign in to YouTube</h2>
        <p className="set-note">Watch YouTube here with your own subscriptions, Watch later and history. Tachyon plays the videos through your server.</p>
        <YouTubeSignIn compact />
      </section>
    );
  else if (q) body = <SearchView q={q} />;
  else if (feed === 'home') body = <HomeView setFeed={setFeed} />;
  else body = <FeedView feed={feed} />;

  const signedIn = !!s?.account;
  return (
    <div className="youtube">
      <StopNotice />
      <header className="lib-head yt-head">
        <div className="lib-title">
          <h1>YouTube</h1>
          {s?.account === 'server' && <span>Using the server's account</span>}
        </div>
        {s?.available && (
          <form className="searchbox yt-search" role="search" onSubmit={search}>
            <IconSearch size={18} />
            <label className="sr-only" htmlFor="yt-q">Search YouTube</label>
            <input id="yt-q" type="search" placeholder="Search YouTube" value={text} onChange={(e) => setText(e.target.value)} autoComplete="off" />
          </form>
        )}
      </header>
      {s?.available && (
        <nav className="chips yt-chips" aria-label="YouTube">
          {FEEDS.filter((f) => !f.signIn || signedIn).map((f) => (
            <button key={f.id} type="button" className={`chip focusable ${!q && feed === f.id ? 'is-on' : ''}`} aria-pressed={!q && feed === f.id} onClick={() => setFeed(f.id)}>{f.label}</button>
          ))}
          {q && <button type="button" className="chip focusable is-on" aria-label={`Searching for ${q}: clear the search`} onClick={() => setFeed('home')}>“{q}” ✕</button>}
        </nav>
      )}
      {body}
    </div>
  );
}
