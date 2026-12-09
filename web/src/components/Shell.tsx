import { useMemo, createContext, useContext, useEffect, useLayoutEffect, useRef, useState, type FormEvent, type ReactNode } from 'react';
import { Link, NavLink, Outlet, useLocation, useNavigate, useSearchParams } from 'react-router-dom';
import { useLibraries } from '../api/hooks';
import { useLiveStatus } from '../api/livetv';
import { useRequestsStatus } from '../api/requests';
import type { Library } from '../api/types';
import { useAuth } from '../lib/auth';
import { useSettings } from '../lib/settings';
import { clockTime } from '../lib/format';
import { useSpatialNav } from '../lib/useSpatialNav';
import { IconBook, IconChevronDown, IconFilm, IconHome, IconImage, IconMusic, IconRadio, IconSearch, IconTv, Logo } from './Icons';
import { MiniPlayer } from './MiniPlayer';
import { useMusicPlayer } from '../lib/musicPlayer';
import { Menu } from './Menu';

const ShellCtx = createContext<{ slot: HTMLElement | null }>({ slot: null });
export const useTopbarSlot = () => useContext(ShellCtx).slot;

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

function SearchBox({ placeholder, compact = false }: { placeholder: string; compact?: boolean }) {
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
    <form className={`searchbox ${compact ? 'searchbox-compact' : ''}`} role="search" onSubmit={submit}>
      <IconSearch size={18} />
      <label className="sr-only" htmlFor="global-search">Search</label>
      <input id="global-search" type="search" placeholder={placeholder} value={value} onChange={(e) => setValue(e.target.value)} autoComplete="off" />
    </form>
  );
}

/** Where a library sits in the nav: the media kinds people browse most come first. */
const KIND_ORDER = ['shows', 'movies', 'anime', 'music', 'photos', 'books', 'live'];

/** The floating glass navigation (desktop). A glass highlight slides to the current section. */
function TopNav({ libraries }: { libraries: Library[] | undefined }) {
  const { data: live } = useLiveStatus();
  const { data: requests } = useRequestsStatus();
  const location = useLocation();
  const sorted = [...(libraries ?? [])].sort((a, b) => (KIND_ORDER.indexOf(a.kind) + 1 || 99) - (KIND_ORDER.indexOf(b.kind) + 1 || 99));
  const main = sorted.slice(0, 5);
  const rest = sorted.slice(5);
  const links: { to: string; label: string; end?: boolean }[] = [
    { to: '/', label: 'Home', end: true },
    ...main.map((l) => ({ to: `/library/${l.id}`, label: l.name })),
    ...(live?.enabled ? [{ to: '/live', label: 'Live TV' }] : []),
  ];
  const more = [
    { key: 'collections', label: 'Collections', href: '/collections' },
    { key: 'watchlist', label: 'Watchlist', href: '/watchlist' },
    { key: 'playlists', label: 'Playlists', href: '/playlists' },
    ...(requests?.enabled ? [{ key: 'requests', label: 'Requests', href: '/requests' }] : []),
    ...(live?.enabled ? [{ key: 'recordings', label: 'Recordings', href: '/recordings' }] : []),
    { key: 'downloads', label: 'Downloads', href: '/downloads' },
    ...rest.map((l) => ({ key: `lib-${l.id}`, label: l.name, href: `/library/${l.id}` })),
  ];
  const listRef = useRef<HTMLDivElement>(null);
  const [pill, setPill] = useState<{ left: number; width: number } | null>(null);
  useLayoutEffect(() => {
    const place = () => {
      const el = listRef.current?.querySelector<HTMLElement>('a.active');
      setPill(el ? { left: el.offsetLeft, width: el.offsetWidth } : null);
    };
    place();
    window.addEventListener('resize', place);
    return () => window.removeEventListener('resize', place);
  }, [location.pathname, libraries, live?.enabled]);
  const [scrolled, setScrolled] = useState(false);
  useEffect(() => {
    const on = () => setScrolled(window.scrollY > 24);
    on();
    window.addEventListener('scroll', on, { passive: true });
    return () => window.removeEventListener('scroll', on);
  }, []);
  return (
    <header className={`topnav-wrap ${scrolled ? 'is-scrolled' : ''}`}>
      <nav className="topnav glass" aria-label="Main">
        <Link to="/" className="brand focusable" aria-label="Tachyon home">
          <Logo size={24} />
          <span>Tachyon</span>
        </Link>
        <div className="topnav-links" ref={listRef}>
          {pill && <span className="topnav-pill" aria-hidden="true" style={{ transform: `translateX(${pill.left}px)`, width: pill.width }} />}
          {links.map((l) => (
            <NavLink key={l.to} to={l.to} end={l.end} className="topnav-link focusable">{l.label}</NavLink>
          ))}
          <Menu
            heading="More"
            items={more}
            button={({ props }) => <button type="button" className="topnav-link topnav-more focusable" {...props}>More<IconChevronDown size={14} /></button>}
          />
        </div>
        <div className="topnav-right">
          <SearchBox placeholder="Search" compact />
          <AccountMenu />
        </div>
      </nav>
    </header>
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
        <span>Tachyon</span>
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

  const [scrolled, setScrolled] = useState(false);
  useEffect(() => {
    if (mode !== 'mobile') return;
    const on = () => setScrolled(window.scrollY > 8);
    on();
    window.addEventListener('scroll', on, { passive: true });
    return () => window.removeEventListener('scroll', on);
  }, [mode]);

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
            <header className={`m-header ${scrolled ? 'is-scrolled' : ''}`}>
              <Link to="/" className="m-brand focusable">Tachyon</Link>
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
        <TopNav libraries={libraries} />
        <div className="d-main">
          {/* Page actions (a library's sort) float under the nav on the right. */}
          <div className="topbar-actions" ref={setSlot} />
          <main id="main" tabIndex={-1}><Outlet /></main>
        </div>
        <MiniPlayer />
      </div>
    </ShellCtx.Provider>
  );
}
