import { Link } from 'react-router-dom';
import { useWanted, type ChartItem } from '../api/charts';
import { tmdbHref } from '../api/tmdb';
import { useFavorites, useWatchlistItems } from '../api/hooks';
import { useDownloads } from '../api/downloads';
import { useMyRequests, useRequestsStatus } from '../api/requests';
import { useYouTubeStatus } from '../api/youtube';
import { PosterCard, Row } from '../components/Cards';
import { IconChevronDown, IconChevronRight, IconDownload, IconFilm, IconHeadphones, IconList, IconMusic, IconPlay, IconSettings, IconTv } from '../components/Icons';
import { useAuth } from '../lib/auth';
import { usePageTitle } from '../lib/usePageTitle';
import { useLibraries } from '../api/hooks';
import { requestState } from './NewHot';
import { fmtBytes } from '../lib/format';
import { profileMark } from '../lib/profileLook';
import { serverSwitcher } from '../lib/serverSwitch';

/** What's yours: My List, downloads and requests, then everything else to browse. */
export default function MyStuff() {
  usePageTitle('My Stuff');
  const { profile, user } = useAuth();
  const name = profile?.name ?? user?.name ?? 'You';
  const switchServer = serverSwitcher();
  const list = useWatchlistItems();
  const loved = useFavorites();
  const wanted = useWanted();
  const waiting: ChartItem[] = (wanted.data?.items ?? []).map((w) => ({ rank: 0, mediaType: w.mediaType, tmdbId: w.tmdbId, title: w.title, year: w.year, overview: null, poster: w.poster, backdrop: null, titleId: null, wanted: true }));
  const downloads = useDownloads();
  const reqStatus = useRequestsStatus();
  const requests = useMyRequests('mine');
  const yt = useYouTubeStatus();
  const { data: libs } = useLibraries();
  const dl = downloads.data ?? [];
  const dlBytes = dl.reduce((n, d) => n + (d.sizeBytes ?? 0), 0);
  const recent = (requests.data?.items ?? []).slice(0, 5);
  const kindIcon = (k: string) => (k === 'music' ? <IconMusic size={18} /> : k === 'books' ? <IconHeadphones size={18} /> : k === 'movies' ? <IconFilm size={18} /> : <IconTv size={18} />);
  const shows = libs?.find((l) => l.kind === 'shows');
  const movies = libs?.find((l) => l.kind === 'movies');
  const tiles = [
    { to: '/collections', label: 'Collections', icon: <IconList size={18} /> },
    ...(libs ?? []).filter((l) => l.count > 0 && l.id !== shows?.id && l.id !== movies?.id && l.kind !== 'live').map((l) => ({ to: `/library/${l.id}`, label: l.name, icon: kindIcon(l.kind) })),
    ...(yt.data?.enabled && !yt.data.restricted ? [{ to: '/youtube', label: 'YouTube', icon: <IconPlay size={18} /> }] : []),
    { to: '/playlists', label: 'Playlists', icon: <IconList size={18} /> },
  ];
  return (
    <div className="mine">
      <header className="mine-head">
        <span className="avatar mine-avatar" aria-hidden="true" style={profile?.color ? { background: profile.color, color: '#07080C' } : undefined}>{profileMark(profile, name)}</span>
        <div className="mine-who">
          <h1>{name}</h1>
          <Link to="/profiles" className="ttab ttab-select focusable">Switch profile<IconChevronDown size={13} /></Link>
          {switchServer && <button type="button" className="ttab ttab-select focusable" onClick={switchServer}>Switch server<IconChevronDown size={13} /></button>}
        </div>
        <Link to="/settings" className="icon-btn focusable" aria-label="Settings"><IconSettings size={22} /></Link>
      </header>
      <div className="mine-acts"><Link to="/party" className="btn focusable">Join a watch party</Link></div>

      {(list.data?.items.length ?? 0) > 0 ? (
        <Row id="mine-list" title="My List" href="/watchlist">
          {list.data!.items.slice(0, 20).map((t) => <PosterCard key={t.id} item={t} />)}
        </Row>
      ) : (
        <section className="row">
          <h2 className="row-title">My List</h2>
          <p className="empty">Nothing saved yet. Press + on anything to keep it here.</p>
        </section>
      )}

      {waiting.length > 0 && (
        <Row id="mine-waiting" title="Coming to My List">
          {waiting.map((w) => (
            <Link key={`${w.mediaType}-${w.tmdbId}`} to={tmdbHref(w.mediaType, w.tmdbId)} className="chart-card focusable" aria-label={`${w.title}, not here yet`}>
              <span className="chart-poster">
                {w.poster ? <img src={w.poster} alt="" loading="lazy" /> : <span className="chart-noart">{w.title}</span>}
                <span className="chart-badge">Not here yet</span>
              </span>
            </Link>
          ))}
        </Row>
      )}

      {(loved.data?.items.length ?? 0) > 0 ? (
        <Row id="mine-loved" title="Loved">
          {loved.data!.items.slice(0, 40).map((t) => <PosterCard key={t.id} item={t} />)}
        </Row>
      ) : (
        <section className="row">
          <h2 className="row-title">Loved</h2>
          <p className="empty">Press the heart on anything you love: it lands here, and your recommendations learn from it.</p>
        </section>
      )}

      <section className="row" aria-labelledby="mine-dr">
        <h2 id="mine-dr" className="row-title"><Link to="/downloads" className="row-title-link focusable">Downloads &amp; Requests<IconChevronRight size={16} /></Link></h2>
        <ul className="hl-list">
          <li>
            <Link to="/downloads" className="hl-row focusable">
              <span className="hl-icon"><IconDownload size={18} /></span>
              <span className="hl-text"><strong>Downloads</strong><span className="dot-label">{dl.length === 0 ? 'Nothing downloaded' : `${dl.length} ready to save${dlBytes ? ` · ${fmtBytes(dlBytes, 1)}` : ''}`}</span></span>
              <IconChevronRight size={16} />
            </Link>
          </li>
          {reqStatus.data?.enabled && recent.map((r) => {
            const s = requestState(r);
            return (
              <li key={r.id}>
                <Link to={r.titleId && r.status === 'available' ? `/title/${r.titleId}` : '/downloads?tab=requests'} className="hl-row focusable">
                  <span className="hl-poster" aria-hidden="true">{r.poster && <img src={r.poster} alt="" loading="lazy" />}</span>
                  <span className="hl-text"><strong>{r.title}</strong><span className="dot-label"><i style={{ background: s.dot }} />{s.label}</span></span>
                  <IconChevronRight size={16} />
                </Link>
              </li>
            );
          })}
        </ul>
      </section>

      <section className="row" aria-labelledby="mine-browse">
        <h2 id="mine-browse" className="row-title">Browse</h2>
        <nav className="tiles" aria-labelledby="mine-browse">
          {tiles.map((t) => <Link key={t.to} to={t.to} className="tile focusable">{t.icon}<span>{t.label}</span></Link>)}
        </nav>
      </section>
    </div>
  );
}
