import { useMemo, createContext, useContext, useEffect, useState, type FormEvent, type ReactNode } from 'react';
import { Link, NavLink, Outlet, useLocation, useNavigate, useSearchParams } from 'react-router-dom';
import { useLibraries, useStatus } from '../api/hooks';
import { useLiveStatus } from '../api/livetv';
import { useRequestsStatus } from '../api/requests';
import type { Library } from '../api/types';
import { useAuth } from '../lib/auth';
import { useSettings } from '../lib/settings';
import { clockTime, fmtBytes, fmtSeconds } from '../lib/format';
import { useSpatialNav } from '../lib/useSpatialNav';
import { IconBook, IconFilm, IconHome, IconImage, IconMusic, IconRadio, IconSearch, IconTv, IconGrid, Logo } from './Icons';
import { MiniPlayer } from './MiniPlayer';
import { useMusicPlayer } from '../lib/musicPlayer';
import { Menu } from './Menu';
import { Skel } from './Skeleton';

const ShellCtx = createContext<{ slot: HTMLElement | null }>({ slot: null });
export const useTopbarSlot = () => useContext(ShellCtx).slot;

function libIcon(l: Library) {
  switch (l.kind) {
    case 'movies': return <IconFilm size={18} />;
    case 'live': return <IconRadio size={18} />;
    case 'music': return <IconMusic size={18} />;
    case 'photos': return <IconImage size={18} />;
    case 'books': return <IconBook size={18} />;
    case 'shows': case 'anime': return <IconTv size={18} />;
    default: return <IconGrid size={18} />;
  }
}

function AccountMenu() {
  const { profile, user, logout } = useAuth();
  const initial = (profile?.name ?? user?.name ?? '?').slice(0, 1).toUpperCase();
  return (
    <Menu
      heading={profile?.name ?? user?.name ?? 'Account'}
      items={[
        { key: 'collections', label: 'Collections', href: '/collections' },
        { key: 'watchlist', label: 'Watchlist', href: '/watchlist' },
        { key: 'playlists', label: 'Playlists', href: '/playlists' },
        { key: 'downloads', label: 'Downloads', href: '/downloads' },
        { key: 'requests', label: 'Requests', href: '/requests' },
        { key: 'profiles', label: 'Switch profile', href: '/profiles' },
        { key: 'settings', label: 'Settings', href: '/settings' },
        ...(user?.admin ? [{ key: 'admin', label: 'Server admin', href: '/admin' }] : []),
        { key: 'out', label: 'Sign out', onSelect: logout },
      ]}
      button={({ props }) => (
        <button type="button" className="avatar focusable" aria-label={`Account: ${profile?.name ?? user?.name ?? 'profile'}`} style={profile?.color ? { background: profile.color, color: '#07080C', borderColor: 'transparent' } : undefined} {...props}>
          {initial}
        </button>
      )}
    />
  );
}

function SearchBox({ placeholder }: { placeholder: string }) {
  const [params] = useSearchParams();
  const location = useLocation();
  const navigate = useNavigate();
  const initial = location.pathname === '/search' ? params.get('q') ?? '' : '';
  const [value, setValue] = useState(initial);
  useEffect(() => setValue(initial), [initial]);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    const q = value.trim();
    if (q) navigate(`/search?q=${encodeURIComponent(q)}`);
  };
  return (
    <form className="searchbox" role="search" onSubmit={submit}>
      <IconSearch size={18} />
      <label className="sr-only" htmlFor="global-search">Search</label>
      <input id="global-search" type="search" placeholder={placeholder} value={value} onChange={(e) => setValue(e.target.value)} autoComplete="off" />
    </form>
  );
}

function StatusCard() {
  const { data: s } = useStatus();
  if (!s) return <div className="health" aria-hidden="true"><Skel style={{ height: 14, width: '60%' }} /><Skel style={{ height: 12 }} /><Skel style={{ height: 6 }} /><Skel style={{ height: 12, width: '80%' }} /></div>;
  const hasBytes = s.indexedBytes != null && s.totalBytes > 0;
  const hasFiles = s.indexedFiles != null && !!s.totalFiles;
  const pct = hasBytes ? Math.min(100, (s.indexedBytes! / s.totalBytes) * 100) : hasFiles ? Math.min(100, (s.indexedFiles! / s.totalFiles!) * 100) : 0;
  const online = s.sources.filter((x) => x.online).length;
  return (
    <div className="health">
      <strong>Library health</strong>
      <span>{hasBytes ? `Indexed ${fmtBytes(s.indexedBytes!)} of ${fmtBytes(s.totalBytes)}` : hasFiles ? `Indexed ${s.indexedFiles!.toLocaleString('en-US')} of ${s.totalFiles!.toLocaleString('en-US')} files` : `${fmtBytes(s.totalBytes)} on sources`}</span>
      <div className="health-bar" role="progressbar" aria-label="Indexed" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(pct)}><i style={{ width: `${pct}%` }} /></div>
      <span>
        {online === s.sources.length ? `${online} sources online` : `${online} of ${s.sources.length} sources online`}
        {s.medianStartMs != null && ` · median start ${fmtSeconds(s.medianStartMs)}`}
      </span>
    </div>
  );
}

function Sidebar({ libraries }: { libraries: Library[] | undefined }) {
  const { data: live } = useLiveStatus();
  const { data: requests } = useRequestsStatus();
  return (
    <aside className="sidebar">
      <Link to="/" className="brand focusable" aria-label="Tachyon home">
        <Logo size={26} />
        <span>TACHYON</span>
      </Link>
      <nav aria-label="Libraries" className="side-nav">
        <NavLink to="/" end className="side-link focusable"><span>Home</span></NavLink>
        <NavLink to="/collections" className="side-link focusable"><span>Collections</span></NavLink>
        <NavLink to="/watchlist" className="side-link focusable"><span>Watchlist</span></NavLink>
        <NavLink to="/playlists" className="side-link focusable"><span>Playlists</span></NavLink>
        {requests?.enabled && <NavLink to="/requests" className="side-link focusable"><span>Requests</span></NavLink>}
        {live?.enabled && (
          <>
            <NavLink to="/live" className="side-link focusable"><span className="side-name"><IconRadio size={18} />Live TV</span></NavLink>
            <NavLink to="/recordings" className="side-link focusable"><span className="side-name"><IconFilm size={18} />Recordings</span></NavLink>
          </>
        )}
        {libraries
          ? libraries.map((l) => (
              <NavLink key={l.id} to={`/library/${l.id}`} className="side-link focusable">
                <span className="side-name">{libIcon(l)}{l.name}</span>
                <span className="side-count">{l.countLabel}</span>
              </NavLink>
            ))
          : Array.from({ length: 7 }, (_, i) => <Skel key={i} style={{ height: 38, borderRadius: 10 }} />)}
      </nav>
      <StatusCard />
    </aside>
  );
}

function useClock(): string {
  const [now, setNow] = useState(() => clockTime(new Date()));
  useEffect(() => {
    const t = setInterval(() => setNow(clockTime(new Date())), 15000);
    return () => clearInterval(t);
  }, []);
  return now;
}

function TvNav({ libraries }: { libraries: Library[] | undefined }) {
  const clock = useClock();
  const { data: live } = useLiveStatus();
  const tabs = (libraries ?? []).filter((l) => ['shows', 'movies', 'anime', 'music', 'photos', 'books', 'live'].includes(l.kind));
  return (
    <nav className="tvnav" aria-label="Main">
      <Link to="/" className="brand focusable" aria-label="Tachyon home">
        <Logo size={34} />
        <span>TACHYON</span>
      </Link>
      <div className="tvnav-links">
        <NavLink to="/" end className="tvnav-link focusable">Home</NavLink>
        <NavLink to="/collections" className="tvnav-link focusable">Collections</NavLink>
        {tabs.map((l) => <NavLink key={l.id} to={`/library/${l.id}`} className="tvnav-link focusable">{l.name}</NavLink>)}
        {live?.enabled && <NavLink to="/live" className="tvnav-link focusable">Live TV</NavLink>}
        <NavLink to="/search" className="tvnav-link focusable" aria-label="Search"><IconSearch size={24} /></NavLink>
      </div>
      <div className="tvnav-right">
        <span>{clock}</span>
        <AccountMenu />
      </div>
    </nav>
  );
}

function tabFor(libraries: Library[] | undefined, kinds: string[]) {
  return libraries?.find((l) => kinds.includes(l.kind));
}

function TabBar({ libraries }: { libraries: Library[] | undefined }) {
  const shows = tabFor(libraries, ['shows']) ?? tabFor(libraries, ['anime']);
  const movies = tabFor(libraries, ['movies']);
  const live = tabFor(libraries, ['live']);
  const { data: tv } = useLiveStatus();
  const music = tabFor(libraries, ['music']);
  const photos = tabFor(libraries, ['photos']);
  const books = tabFor(libraries, ['books']);
  const tabs: { to: string; label: string; icon: ReactNode; end?: boolean }[] = [
    { to: '/', label: 'Home', icon: <IconHome />, end: true },
    ...(shows ? [{ to: `/library/${shows.id}`, label: 'Shows', icon: <IconTv /> }] : []),
    ...(movies ? [{ to: `/library/${movies.id}`, label: 'Movies', icon: <IconFilm /> }] : []),
    ...(music ? [{ to: `/library/${music.id}`, label: 'Music', icon: <IconMusic /> }] : []),
    ...(photos ? [{ to: `/library/${photos.id}`, label: 'Photos', icon: <IconImage /> }] : []),
    ...(books ? [{ to: `/library/${books.id}`, label: 'Books', icon: <IconBook /> }] : []),
    ...(live ? [{ to: `/library/${live.id}`, label: 'Live', icon: <IconRadio /> }] : tv?.enabled ? [{ to: '/live', label: 'Live', icon: <IconRadio /> }] : []),
    { to: '/search', label: 'Search', icon: <IconSearch /> },
  ];
  return (
    <nav className="tabbar" aria-label="Main">
      {tabs.map((t) => (
        <NavLink key={t.to} to={t.to} end={t.end} className="tab focusable">
          {t.icon}
          <span>{t.label}</span>
        </NavLink>
      ))}
    </nav>
  );
}

export function Shell() {
  const { mode } = useSettings();
  const { data: allLibraries } = useLibraries();
  // Empty libraries (an unused DVR "Recordings" library, one still scanning for the first time)
  // only clutter the navigation; they stay reachable by link and in the admin.
  const libraries = useMemo(() => (allLibraries && allLibraries.some((l) => l.count > 0) ? allLibraries.filter((l) => l.count > 0) : allLibraries), [allLibraries]);
  const [slot, setSlot] = useState<HTMLElement | null>(null);
  const location = useLocation();
  const hasMusic = useMusicPlayer().current !== null;
  useSpatialNav(mode === 'tv');

  useEffect(() => {
    if (!location.hash) window.scrollTo(0, 0);
  }, [location.pathname]); // eslint-disable-line react-hooks/exhaustive-deps

  const isPlayer = location.pathname.startsWith('/play/') || location.pathname.startsWith('/live/') || location.pathname.startsWith('/read/');
  const isTitle = location.pathname.startsWith('/title/');

  if (isPlayer) {
    return (
      <ShellCtx.Provider value={{ slot: null }}>
        <main id="main" className="shell-bare"><Outlet /></main>
      </ShellCtx.Provider>
    );
  }

  if (mode === 'tv') {
    return (
      <ShellCtx.Provider value={{ slot }}>
        <a className="skip-link" href="#main">Skip to content</a>
        <div className={`shell shell-tv ${hasMusic ? 'has-miniplayer' : ''}`}>
          <TvNav libraries={libraries} />
          <main id="main" tabIndex={-1}><Outlet /></main>
          <MiniPlayer />
        </div>
      </ShellCtx.Provider>
    );
  }

  if (mode === 'mobile') {
    return (
      <ShellCtx.Provider value={{ slot }}>
        <a className="skip-link" href="#main">Skip to content</a>
        <div className={`shell shell-mobile ${hasMusic ? 'has-miniplayer' : ''}`}>
          {!isTitle && (
            <header className="m-header">
              <Link to="/" className="m-brand focusable">TACHYON</Link>
              <AccountMenu />
            </header>
          )}
          <main id="main" tabIndex={-1}><Outlet /></main>
          <MiniPlayer />
          <TabBar libraries={libraries} />
        </div>
      </ShellCtx.Provider>
    );
  }

  return (
    <ShellCtx.Provider value={{ slot }}>
      <a className="skip-link" href="#main">Skip to content</a>
      <div className={`shell shell-desktop ${hasMusic ? 'has-miniplayer' : ''}`}>
        <Sidebar libraries={libraries} />
        <div className="d-main">
          <div className="topbar">
            <SearchBox placeholder={libraries ? 'Search your library' : 'Search'} />
            <div className="topbar-actions" ref={setSlot} />
            <AccountMenu />
          </div>
          <main id="main" tabIndex={-1}><Outlet /></main>
        </div>
        <MiniPlayer />
      </div>
    </ShellCtx.Provider>
  );
}
