import { watchHostCrashNotes } from '../lib/hostCrash';
import { useMemo, createContext, useContext, useEffect, useState, type ReactNode } from 'react';
import { Link, Navigate, NavLink, Outlet, useLocation, useNavigate } from 'react-router-dom';
import { useLibraries } from '../api/hooks';
import { useTaste } from '../api/taste';
import { useLiveStatus } from '../api/livetv';
import { useYouTubeStatus } from '../api/youtube';
import { useRequestsStatus } from '../api/requests';
import { NotificationBell } from './NotificationBell';
import { TuneLink } from './TuneLink';
import type { Library } from '../api/types';
import { useAuth } from '../lib/auth';
import { useSettings } from '../lib/settings';
import { clockTime } from '../lib/format';
import { useSpatialNav } from '../lib/useSpatialNav';
import { useRestoreOnBack } from '../lib/restoreOnBack';
import { IconBolt, IconBook, IconChevronDown, IconCourse, IconFilm, IconHome, IconImage, IconMusic, IconPlay, IconRadio, IconSearch, IconTv, IconUser, Logo } from './Icons';
import { MiniPlayer } from './MiniPlayer';
import { useMusicPlayer } from '../lib/musicPlayer';
import { Menu, type MenuItem } from './Menu';
import { groupLibraries } from '../lib/navPins';
import { profileMark } from '../lib/profileLook';
import { serverSwitcher } from '../lib/serverSwitch';

const ShellCtx = createContext<{ slot: HTMLElement | null }>({ slot: null });
export const useTopbarSlot = () => useContext(ShellCtx).slot;

function AccountMenu({ tab = false }: { tab?: boolean }) {
  const { profile, user, logout } = useAuth();
  const initial = profileMark(profile ?? { name: user?.name });
  const switchServer = serverSwitcher();
  return (
    <Menu
      heading={profile?.name ?? user?.name ?? 'Account'}
      items={[
        { key: 'mine', label: 'My Stuff', href: '/mine' },
        { key: 'profiles', label: 'Switch profile', href: '/profiles' },
        ...(switchServer ? [{ key: 'server', label: 'Switch server', onSelect: switchServer }] : []),
        { key: 'settings', label: 'Settings', href: '/settings' },
        ...(user?.admin ? [{ key: 'admin', label: 'Server admin', href: '/admin' }] : []),
        { key: 'out', label: 'Sign out', onSelect: logout },
      ]}
      placement={tab ? 'top' : 'bottom'}
      button={({ props, open }) => tab ? (
        <button type="button" className={`tab focusable ${open ? 'active' : ''}`} {...props}>
          <IconUser />
          <span>Profile</span>
        </button>
      ) : (
        <button type="button" className="avatar focusable" aria-label={`Account: ${profile?.name ?? user?.name ?? 'profile'}`} style={profile?.color ? { background: profile.color, color: '#07080C', borderColor: 'transparent' } : undefined} {...props}>
          {initial}
        </button>
      )}
    />
  );
}

const KIND_ICON: Record<string, (p: { size?: number }) => ReactNode> = { movies: IconFilm, shows: IconTv, anime: IconTv, music: IconMusic, photos: IconImage, books: IconBook, courses: IconCourse, live: IconRadio };

/** YouTube shows in the navigation when the server has it (even before signing in, to find it). */
function useYouTubeOn(): boolean {
  const { data } = useYouTubeStatus();
  return !!data?.enabled && !data.restricted;
}

/**
 * The places every app shares (docs/design.md): Home, Shows, Movies, Live TV, New & Hot, My List,
 * and Browse for the rest. Shows and Movies are the first library of each kind; any others are in
 * Browse.
 */
function usePlaces(libraries: Library[] | undefined) {
  const { data: live } = useLiveStatus();
  const { data: requests } = useRequestsStatus();
  const ytOn = useYouTubeOn();
  const liveOn = !!live?.enabled;
  const libs = useMemo(() => libraries ?? [], [libraries]);
  const shows = libs.find((l) => l.kind === 'shows');
  const movies = libs.find((l) => l.kind === 'movies');
  const main = [
    ...(shows ? [{ to: `/library/${shows.id}`, label: 'Shows' }] : []),
    ...(movies ? [{ to: `/library/${movies.id}`, label: 'Movies' }] : []),
    ...(liveOn ? [{ to: '/live', label: 'Live TV' }] : []),
    { to: '/new', label: 'New & Hot' },
    { to: '/watchlist', label: 'My List' },
  ];
  const browse: MenuItem[] = [];
  for (const g of groupLibraries(libs.filter((l) => l.id !== shows?.id && l.id !== movies?.id && !(liveOn && l.kind === 'live')))) {
    for (const l of g.libraries) {
      const Icon = KIND_ICON[l.kind];
      browse.push({ key: l.id, label: l.name, hint: l.countLabel, href: `/library/${l.id}`, icon: Icon ? <Icon size={18} /> : undefined });
    }
  }
  if (ytOn) browse.push({ key: 'youtube', label: 'YouTube', href: '/youtube', icon: <IconPlay size={18} /> });
  browse.push({ key: 'sec-yours', label: 'Yours', section: true });
  browse.push({ key: 'collections', label: 'Collections', href: '/collections' });
  browse.push({ key: 'playlists', label: 'Playlists', href: '/playlists' });
  browse.push({ key: 'downloads', label: 'Downloads', href: '/downloads' });
  if (requests?.enabled) browse.push({ key: 'requests', label: 'Requests', href: '/requests' });
  if (liveOn) browse.push({ key: 'recordings', label: 'Recordings', href: '/recordings' });
  // Type the code a friend sent: TVs and the Xbox can't open an invite link.
  browse.push({ key: 'party', label: 'Join a watch party', href: '/party' });
  return { main, browse, liveOn };
}

/**
 * Desktop: the search box lives in the header. It writes what you type into the Search page's address (?q=), so the page
 * shows the results under it and Back, kind and category picks keep working; the page's own box stays hidden here.
 */
export function NavSearch() {
  const location = useLocation();
  const navigate = useNavigate();
  const onSearch = location.pathname === '/search';
  const params = new URLSearchParams(onSearch ? location.search : '');
  const urlQ = params.get('q') ?? '';
  const ask = onSearch && params.get('mode') === 'ask';
  const [text, setText] = useState(urlQ);
  useEffect(() => setText(urlQ), [urlQ]);
  const change = (v: string) => {
    setText(v);
    const next = new URLSearchParams(params);
    if (v) next.set('q', v);
    else next.delete('q');
    const qs = next.toString();
    navigate(`/search${qs ? `?${qs}` : ''}`, { replace: onSearch });
  };
  return (
    <form className={`topnav-searchbox ${onSearch ? 'active' : ''}`} role="search" onSubmit={(e) => e.preventDefault()}>
      <IconSearch size={18} />
      <label className="sr-only" htmlFor="nav-search">Search</label>
      <input
        id="nav-search"
        type="search"
        className="focusable"
        placeholder="Search"
        value={text}
        readOnly={ask}
        autoComplete="off"
        onFocus={() => { if (!onSearch) navigate('/search'); }}
        onChange={(e) => change(e.target.value)}
      />
    </form>
  );
}

/** Desktop and TV: wordmark, one frosted bar of places, then the bell and the profile picture. */
function TopNav({ libraries, tv = false }: { libraries: Library[] | undefined; tv?: boolean }) {
  const location = useLocation();
  const { main, browse } = usePlaces(libraries);
  const isMain = main.some((m) => location.pathname === m.to || location.pathname.startsWith(`${m.to}/`)) || location.pathname === '/';
  const inBrowse = !isMain && browse.some((m) => m.href && location.pathname.startsWith(m.href));
  const [scrolled, setScrolled] = useState(false);
  useEffect(() => {
    const on = () => setScrolled(window.scrollY > 24);
    on();
    window.addEventListener('scroll', on, { passive: true });
    return () => window.removeEventListener('scroll', on);
  }, []);
  const clock = useClock();
  return (
    <header className={`topnav-wrap ${tv ? 'is-tv' : ''} ${scrolled ? 'is-scrolled' : ''}`}>
      <Link to="/" className="brand focusable" aria-label="Tachyon home">
        <Logo size={tv ? 34 : 22} />
        <span>Tachyon</span>
      </Link>
      <nav className="topnav frost" aria-label="Main">
        {tv
          ? <NavLink to="/search" className="topnav-link topnav-search focusable" aria-label="Search"><IconSearch size={26} /></NavLink>
          : <NavSearch />}
        <NavLink to="/" end className="topnav-link focusable">Home</NavLink>
        {main.map((d) => <NavLink key={d.to} to={d.to} className="topnav-link focusable">{d.label}</NavLink>)}
        <Menu
          heading="Browse"
          showHeading={false}
          className="libs"
          align="start"
          items={browse}
          button={({ props, open }) => (
            <button type="button" className={`topnav-link topnav-more focusable ${inBrowse ? 'active' : ''} ${open ? 'is-open' : ''}`} {...props}>Browse<IconChevronDown size={tv ? 22 : 14} /></button>
          )}
        />
      </nav>
      <div className="topnav-right">
        {tv && <span className="topnav-clock">{clock}</span>}
        <NotificationBell />
        <TuneLink />
        <AccountMenu />
      </div>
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

const MINE = ['/mine', '/watchlist', '/downloads', '/requests', '/collections', '/playlists', '/settings', '/youtube', '/recordings', '/issues'];

/** Phone: a frosted bar with four places, and Search on its own beside it (five, like iOS). */
function TabBar({ libraries }: { libraries: Library[] | undefined }) {
  const location = useLocation();
  const { liveOn } = usePlaces(libraries);
  const tab = (to: string, label: string, icon: ReactNode, active?: boolean) => (
    <NavLink key={to} to={to} end={to === '/'} className={({ isActive }) => `tab focusable ${isActive || active ? 'active' : ''}`}>{icon}<span>{label}</span></NavLink>
  );
  const inMine = MINE.some((p) => location.pathname.startsWith(p)) || location.pathname.startsWith('/library/');
  return (
    <div className="tabbar-wrap">
      <nav className="tabbar frost" aria-label="Main">
        {tab('/', 'Home', <IconHome />)}
        {liveOn && tab('/live', 'Live TV', <IconTv />)}
        {tab('/new', 'New & Hot', <IconBolt />)}
        {tab('/mine', 'My Stuff', <IconUser />, inMine)}
      </nav>
      <NavLink to="/search" className="tab-search frost focusable" aria-label="Search"><IconSearch /></NavLink>
    </div>
  );
}

export function Shell() {
  useEffect(() => watchHostCrashNotes(), []);
  const { mode } = useSettings();
  const { data: allLibraries } = useLibraries();
  // Empty libraries (an unused DVR "Recordings" library, one still scanning for the first time)
  // only clutter the navigation; they stay reachable by link and in the admin.
  const libraries = useMemo(() => (allLibraries && allLibraries.some((l) => l.count > 0) ? allLibraries.filter((l) => l.count > 0) : allLibraries), [allLibraries]);
  const [slot, setSlot] = useState<HTMLElement | null>(null);
  const location = useLocation();
  const hasMusic = useMusicPlayer().current !== null;
  useSpatialNav(mode === 'tv');

  // A new page starts at the top; Back returns to where the page was left, card and all.
  useRestoreOnBack(mode === 'tv');

  const [scrolled, setScrolled] = useState(false);
  useEffect(() => {
    if (mode !== 'mobile') return;
    const on = () => setScrolled(window.scrollY > 8);
    on();
    window.addEventListener('scroll', on, { passive: true });
    return () => window.removeEventListener('scroll', on);
  }, [mode]);

  const isPlayer = location.pathname.startsWith('/play/') || location.pathname.startsWith('/youtube/watch/') || (location.pathname.startsWith('/live/') && !location.pathname.startsWith('/live/network/')) || location.pathname.startsWith('/read/');
  const isTitle = location.pathname.startsWith('/title/');
  // A profile that hasn't told us its taste (or skipped) is asked once, on whichever device it opens.
  const taste = useTaste();
  if (taste.data?.needsOnboarding && !isPlayer) return <Navigate to="/taste" replace />;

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
          <TopNav libraries={libraries} tv />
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
              <Link to="/" className="m-brand focusable"><Logo size={22} /><span>Tachyon</span></Link>
              <NotificationBell />
              <TuneLink />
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
