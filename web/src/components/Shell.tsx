import { useMemo, createContext, useContext, useEffect, useLayoutEffect, useRef, useState, type FormEvent, type ReactNode } from 'react';
import { Link, Navigate, NavLink, Outlet, useLocation, useNavigate, useSearchParams } from 'react-router-dom';
import { useLibraries } from '../api/hooks';
import { useTaste } from '../api/taste';
import { useLiveStatus } from '../api/livetv';
import { useYouTubeStatus } from '../api/youtube';
import { useRequestsStatus } from '../api/requests';
import { NotificationBell } from './NotificationBell';
import type { Library } from '../api/types';
import { useAuth } from '../lib/auth';
import { useSettings } from '../lib/settings';
import { clockTime } from '../lib/format';
import { useSpatialNav } from '../lib/useSpatialNav';
import { IconBook, IconChevronDown, IconFilm, IconHome, IconImage, IconLibraries, IconMusic, IconPlay, IconRadio, IconSearch, IconTv, IconUser, Logo } from './Icons';
import { MiniPlayer } from './MiniPlayer';
import { useMusicPlayer } from '../lib/musicPlayer';
import { Menu, type MenuItem } from './Menu';
import { LIVE_PIN, YOUTUBE_PIN, fitCount, groupLibraries, loadPins, resolvePins, savePins, togglePin } from '../lib/navPins';

const ShellCtx = createContext<{ slot: HTMLElement | null }>({ slot: null });
export const useTopbarSlot = () => useContext(ShellCtx).slot;

function AccountMenu({ tab = false }: { tab?: boolean }) {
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

const KIND_ICON: Record<string, (p: { size?: number }) => ReactNode> = { movies: IconFilm, shows: IconTv, anime: IconTv, music: IconMusic, photos: IconImage, books: IconBook, live: IconRadio };

/** Pinned destinations for this profile (saved in localStorage); defaults to the first library of each kind. */
function useNavPins(libraries: Library[] | undefined, liveEnabled: boolean) {
  const { profileId } = useAuth();
  const ytOn = useYouTubeOn();
  const [stored, setStored] = useState<string[] | null>(() => loadPins(profileId));
  useEffect(() => setStored(loadPins(profileId)), [profileId]);
  const libs = useMemo(() => libraries ?? [], [libraries]);
  const pins = useMemo(() => resolvePins(stored, libs, liveEnabled, ytOn), [stored, libs, liveEnabled, ytOn]);
  // YouTube is new: pin it once for profiles that already chose their pins (they can unpin it)
  useEffect(() => {
    if (!ytOn || !stored) return;
    const flag = `tachyon.navpins.youtube-added.${profileId ?? 'default'}`;
    try {
      if (localStorage.getItem(flag)) return;
      localStorage.setItem(flag, '1');
    } catch {
      return;
    }
    if (stored.includes(YOUTUBE_PIN)) return;
    const next = [...stored, YOUTUBE_PIN];
    setStored(next);
    savePins(profileId, next);
  }, [ytOn, stored, profileId]);
  const toggle = (id: string) => {
    const next = togglePin(pins, id);
    setStored(next);
    savePins(profileId, next);
  };
  return { pins, toggle, ytOn };
}

/** YouTube shows in the navigation when the server has it (even before signing in, to find it). */
function useYouTubeOn(): boolean {
  const { data } = useYouTubeStatus();
  return !!data?.enabled && !data.restricted;
}

interface Dest { id: string; to: string; label: string }

/** Every library by type, then Live TV and the other places, each with a pin toggle where it can be pinned. */
function libraryMenuItems(libraries: Library[], liveEnabled: boolean, pins: string[], toggle: (id: string) => void, more: MenuItem[], ytOn = false): MenuItem[] {
  const items: MenuItem[] = [];
  const pinOf = (id: string, name: string) => ({ pinned: pins.includes(id), label: `${pins.includes(id) ? 'Unpin' : 'Pin'} ${name}`, onToggle: () => toggle(id) });
  // Libraries in type order with no subheadings (the icons say the type), then Live TV, which is a
  // library too, then everything else under More.
  for (const g of groupLibraries(libraries.filter((l) => !(liveEnabled && l.kind === 'live')))) {
    for (const l of g.libraries) {
      const Icon = KIND_ICON[l.kind];
      items.push({ key: l.id, label: l.name, hint: l.countLabel, href: `/library/${l.id}`, icon: Icon ? <Icon size={18} /> : undefined, pin: pinOf(l.id, l.name) });
    }
  }
  if (liveEnabled) items.push({ key: LIVE_PIN, label: 'Live TV', href: '/live', icon: <IconRadio size={18} />, pin: pinOf(LIVE_PIN, 'Live TV') });
  if (ytOn) items.push({ key: YOUTUBE_PIN, label: 'YouTube', href: '/youtube', icon: <IconPlay size={18} />, pin: pinOf(YOUTUBE_PIN, 'YouTube') });
  if (more.length > 0) items.push({ key: 'sec-more', label: 'More', section: true });
  return [...items, ...more];
}

/**
 * Show as many leading items as fit. A hidden copy of the row (container > [first, ...items, last])
 * is measured; `first` and `last` always stay. Returns how many of the items are visible.
 */
function useFitCount(container: React.RefObject<HTMLElement | null>, measure: React.RefObject<HTMLElement | null>, deps: unknown[]): number {
  const [count, setCount] = useState(0);
  useLayoutEffect(() => {
    const el = container.current;
    if (!el) return;
    const run = () => {
      const kids = Array.from(measure.current?.children ?? []) as HTMLElement[];
      if (kids.length < 2) return setCount(0);
      const w = kids.map((k) => k.getBoundingClientRect().width);
      const gap = parseFloat(getComputedStyle(el).columnGap) || 0;
      const room = el.clientWidth - w[0] - w[w.length - 1] - gap * 2;
      setCount(fitCount(w.slice(1, -1), room, gap));
    };
    run();
    const ro = new ResizeObserver(run);
    ro.observe(el);
    return () => ro.disconnect();
  }, deps); // eslint-disable-line react-hooks/exhaustive-deps
  return count;
}

/** The floating glass navigation (desktop). A glass highlight slides to the current section. */
function TopNav({ libraries }: { libraries: Library[] | undefined }) {
  const { data: live } = useLiveStatus();
  const { data: requests } = useRequestsStatus();
  const location = useLocation();
  const liveOn = !!live?.enabled;
  const libs = useMemo(() => libraries ?? [], [libraries]);
  const { pins, toggle, ytOn } = useNavPins(libraries, liveOn);
  const dests: Dest[] = pins.flatMap((id): Dest[] => {
    if (id === LIVE_PIN) return [{ id, to: '/live', label: 'Live TV' }];
    if (id === YOUTUBE_PIN) return [{ id, to: '/youtube', label: 'YouTube' }];
    const l = libs.find((x) => x.id === id);
    return l ? [{ id, to: `/library/${l.id}`, label: l.name }] : [];
  });
  const more: MenuItem[] = [
    { key: 'collections', label: 'Collections', href: '/collections' },
    { key: 'watchlist', label: 'Watchlist', href: '/watchlist' },
    { key: 'playlists', label: 'Playlists', href: '/playlists' },
    ...(requests?.enabled ? [{ key: 'requests', label: 'Requests', href: '/requests' }] : []),
    ...(liveOn ? [{ key: 'recordings', label: 'Recordings', href: '/recordings' }] : []),
    { key: 'downloads', label: 'Downloads', href: '/downloads' },
  ];
  const listRef = useRef<HTMLDivElement>(null);
  const measureRef = useRef<HTMLDivElement>(null);
  const fit = useFitCount(listRef, measureRef, [dests.map((d) => d.label).join('|')]);
  const shown = dests.slice(0, fit);
  const hereLibrary = /^\/library\/([^/]+)/.exec(location.pathname)?.[1];
  const inMenu = (hereLibrary ? !shown.some((d) => d.id === hereLibrary) : location.pathname === '/live' ? !shown.some((d) => d.id === LIVE_PIN) : location.pathname.startsWith('/youtube') ? !shown.some((d) => d.id === YOUTUBE_PIN) : more.some((m) => m.href && location.pathname.startsWith(m.href)));
  const [pill, setPill] = useState<{ left: number; width: number } | null>(null);
  useLayoutEffect(() => {
    const place = () => {
      // Measured against the row itself: the Libraries button sits inside the menu's own
      // positioned wrapper, so its offsetLeft would put the pill at the start of the row.
      const list = listRef.current;
      const el = list?.querySelector<HTMLElement>('.topnav-link.active');
      setPill(el && list ? { left: el.getBoundingClientRect().left - list.getBoundingClientRect().left, width: el.offsetWidth } : null);
    };
    place();
    window.addEventListener('resize', place);
    return () => window.removeEventListener('resize', place);
  }, [location.pathname, fit, inMenu, libraries, liveOn]);
  const [scrolled, setScrolled] = useState(false);
  useEffect(() => {
    const on = () => setScrolled(window.scrollY > 24);
    on();
    window.addEventListener('scroll', on, { passive: true });
    return () => window.removeEventListener('scroll', on);
  }, []);
  const librariesButton = (cls: string, open = false, props: Record<string, unknown> = {}) => (
    <button type="button" className={`topnav-link topnav-more focusable ${cls} ${open ? 'is-open' : ''}`} {...props}>Libraries<IconChevronDown size={14} /></button>
  );
  return (
    <header className={`topnav-wrap ${scrolled ? 'is-scrolled' : ''}`}>
      <nav className="topnav glass" aria-label="Main">
        <Link to="/" className="brand focusable" aria-label="Tachyon home">
          <Logo size={24} />
          <span>Tachyon</span>
        </Link>
        <div className="topnav-links" ref={listRef}>
          {pill && <span className="topnav-pill" aria-hidden="true" style={{ transform: `translateX(${pill.left}px)`, width: pill.width }} />}
          <NavLink to="/" end className="topnav-link focusable">Home</NavLink>
          {shown.map((d) => <NavLink key={d.id} to={d.to} className="topnav-link focusable">{d.label}</NavLink>)}
          <Menu
            heading="Libraries"
            showHeading={false}
            className="libs"
            align="start"
            items={libraryMenuItems(libs, liveOn, pins, toggle, more, ytOn)}
            button={({ props, open }) => librariesButton(inMenu ? 'active' : '', open, props)}
          />
          <div className="topnav-measure" ref={measureRef} aria-hidden="true">
            <span className="topnav-link">Home</span>
            {dests.map((d) => <span key={d.id} className="topnav-link">{d.label}</span>)}
            {librariesButton('')}
          </div>
        </div>
        <div className="topnav-right">
          <SearchBox placeholder="Search" compact />
          <NotificationBell />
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
  const liveOn = !!live?.enabled;
  const libs = useMemo(() => libraries ?? [], [libraries]);
  const { pins, toggle, ytOn } = useNavPins(libraries, liveOn);
  const dests: Dest[] = pins.flatMap((id): Dest[] => {
    if (id === LIVE_PIN) return [{ id, to: '/live', label: 'Live TV' }];
    if (id === YOUTUBE_PIN) return [{ id, to: '/youtube', label: 'YouTube' }];
    const l = libs.find((x) => x.id === id);
    return l ? [{ id, to: `/library/${l.id}`, label: l.name }] : [];
  });
  const listRef = useRef<HTMLDivElement>(null);
  const measureRef = useRef<HTMLDivElement>(null);
  const fit = useFitCount(listRef, measureRef, [dests.map((d) => d.label).join('|')]);
  const more: MenuItem[] = [
    { key: 'collections', label: 'Collections', href: '/collections' },
    { key: 'watchlist', label: 'Watchlist', href: '/watchlist' },
    { key: 'playlists', label: 'Playlists', href: '/playlists' },
  ];
  const button = (props: Record<string, unknown> = {}) => <button type="button" className="tvnav-link focusable" {...props}>Libraries<IconChevronDown size={24} /></button>;
  return (
    <nav className="tvnav" aria-label="Main">
      <Link to="/" className="brand focusable" aria-label="Tachyon home">
        <Logo size={34} />
        <span>Tachyon</span>
      </Link>
      <div className="tvnav-links" ref={listRef}>
        <NavLink to="/" end className="tvnav-link focusable">Home</NavLink>
        {dests.slice(0, fit).map((d) => <NavLink key={d.id} to={d.to} className="tvnav-link focusable">{d.label}</NavLink>)}
        <Menu heading="Libraries" showHeading={false} className="libs" align="start" items={libraryMenuItems(libs, liveOn, pins, toggle, more, ytOn)} button={({ props }) => button(props)} />
        <div className="tvnav-measure" ref={measureRef} aria-hidden="true">
          <span className="tvnav-link">Home</span>
          {dests.map((d) => <span key={d.id} className="tvnav-link">{d.label}</span>)}
          {button()}
        </div>
      </div>
      <NavLink to="/search" className="tvnav-link focusable" aria-label="Search"><IconSearch size={24} /></NavLink>
      <div className="tvnav-right">
        <span>{clock}</span>
        <AccountMenu />
      </div>
    </nav>
  );
}

/** Phone tab bar: five tabs at most. Every library lives in the Libraries sheet. */
function TabBar({ libraries }: { libraries: Library[] | undefined }) {
  const { data: live } = useLiveStatus();
  const { data: requests } = useRequestsStatus();
  const location = useLocation();
  const liveOn = !!live?.enabled;
  const libs = useMemo(() => libraries ?? [], [libraries]);
  const { pins, toggle, ytOn } = useNavPins(libraries, liveOn);
  const more: MenuItem[] = [
    { key: 'collections', label: 'Collections', href: '/collections' },
    { key: 'watchlist', label: 'Watchlist', href: '/watchlist' },
    { key: 'playlists', label: 'Playlists', href: '/playlists' },
    ...(requests?.enabled ? [{ key: 'requests', label: 'Requests', href: '/requests' }] : []),
  ];
  const inSheet = location.pathname.startsWith('/library/') || (location.pathname === '/live' && !pins.includes(LIVE_PIN)) || (location.pathname.startsWith('/youtube') && !pins.includes(YOUTUBE_PIN));
  const tab = (to: string, label: string, icon: ReactNode, end?: boolean) => (
    <NavLink key={to} to={to} end={end} className="tab focusable">{icon}<span>{label}</span></NavLink>
  );
  return (
    <nav className="tabbar" aria-label="Main">
      {tab('/', 'Home', <IconHome />, true)}
      {tab('/search', 'Search', <IconSearch />)}
      <Menu
        heading="Libraries"
        className="libs"
        placement="top"
        items={libraryMenuItems(libs, liveOn, pins, toggle, more, ytOn)}
        button={({ props, open }) => (
          <button type="button" className={`tab focusable ${inSheet || open ? 'active' : ''}`} {...props}>
            <IconLibraries />
            <span>Libraries</span>
          </button>
        )}
      />
      {liveOn && pins.includes(LIVE_PIN) ? tab('/live', 'Live TV', <IconRadio />) : ytOn && pins.includes(YOUTUBE_PIN) ? tab('/youtube', 'YouTube', <IconPlay />) : null}
      <AccountMenu tab />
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
              <NotificationBell />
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
