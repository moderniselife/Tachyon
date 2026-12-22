import { Suspense, useEffect, useRef, useState } from 'react';
import { Link, NavLink, Navigate, Outlet, useLocation } from 'react-router-dom';
import { Logo, IconBack, IconClose } from '../components/Icons';
import { useAuth } from '../lib/auth';
import { readJson, writeJson } from '../lib/storage';
import { badgesFrom, useAttention, type NavBadges } from './attention';
import Find, { FindIcon } from './Find';
import { groupOf, NAV, type NavGroup } from './nav';
import { ToastProvider } from './toast';
import { ConfirmProvider, Loading } from './ui';
import './admin.css';

const FOLDED = 'tachyon.admin.folded';
const MAC = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform);

function Badge({ badges, group }: { badges: NavBadges; group: NavGroup['pages'] }) {
  const marks = group.map((p) => p.badge && badges[p.badge]).filter((b) => !!b);
  if (!marks.length) return null;
  const count = marks.reduce((n, b) => n + b.count, 0);
  return (
    <b className="ad-nav-badge">
      <span className="sr-only">{marks.map((b) => b.text).join(', ')}</span>
      {count > 0 && <span aria-hidden="true">{count > 99 ? '99+' : count}</span>}
      {marks.some((b) => b.bad) && <i aria-hidden="true" />}
    </b>
  );
}

/** Every page, grouped. Groups fold, and a folded group still shows what is waiting inside it. */
function NavList({ badges }: { badges: NavBadges }) {
  const { pathname } = useLocation();
  const [folded, setFolded] = useState<string[]>(() => readJson<string[]>(FOLDED, []));
  const here = groupOf(pathname)?.id;
  const nav = useRef<HTMLElement>(null);
  const save = (next: string[]) => {
    setFolded(next);
    writeJson(FOLDED, next);
  };
  // Arriving on a page (from Find or a link) opens its group and brings it into view.
  useEffect(() => {
    if (here) setFolded((f) => (f.includes(here) ? f.filter((x) => x !== here) : f));
    nav.current?.querySelector('[aria-current="page"]')?.scrollIntoView?.({ block: 'nearest' });
  }, [here, pathname]);
  return (
    <nav aria-label="Admin sections" className="ad-nav" ref={nav}>
      {NAV.map((g) => {
        const shut = !!g.label && folded.includes(g.id);
        return (
          <div key={g.id} className="ad-nav-group">
            {g.label && (
              <button type="button" className="ad-nav-head focusable" aria-expanded={!shut} onClick={() => save(shut ? folded.filter((x) => x !== g.id) : [...folded, g.id])}>
                <span>{g.label}</span>
                {shut && <Badge badges={badges} group={g.pages} />}
                <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={2.4} strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="M5 9l7 7 7-7" /></svg>
              </button>
            )}
            {!shut &&
              g.pages.map((p) => (
                <NavLink key={p.to} to={p.to} end={p.end} className="ad-nav-link focusable">
                  <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={1.8} strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d={p.icon} /></svg>
                  <span>{p.label}</span>
                  <Badge badges={badges} group={[p]} />
                </NavLink>
              ))}
          </div>
        );
      })}
    </nav>
  );
}

const Brand = () => (
  <Link to="/admin" className="ad-brand focusable" aria-label="Tachyon admin">
    <Logo size={26} />
    <span>Tachyon</span>
    <em>Admin</em>
  </Link>
);

const Back = () => <Link to="/" className="ad-back focusable"><IconBack size={18} />Back to Tachyon</Link>;

/** The phone and tablet menu: the whole sidebar, full screen. */
function Menu({ badges, onClose, onFind }: { badges: NavBadges; onClose: () => void; onFind: () => void }) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    const d = ref.current;
    if (d && !d.open && typeof d.showModal === 'function') d.showModal();
    return () => {
      if (d?.open) d.close();
    };
  }, []);
  return (
    <dialog ref={ref} className="ad-menu" aria-label="Menu" onCancel={(e) => { e.preventDefault(); onClose(); }} onClick={(e) => { if ((e.target as HTMLElement).closest('a')) onClose(); }}>
      <div className="ad-top-bar">
        <Brand />
        <button type="button" className="icon-btn focusable" aria-label="Close the menu" onClick={onClose}><IconClose size={22} /></button>
      </div>
      <div className="ad-menu-body">
        <button type="button" className="ad-find-btn focusable" onClick={onFind}><FindIcon /><span>Find a page or setting</span></button>
        <NavList badges={badges} />
        <Back />
      </div>
    </dialog>
  );
}

/** Scrolls to a setting Find linked to, once its page has loaded, and marks it for a moment. */
function useSettingInView(hash: string, key: string) {
  useEffect(() => {
    const id = decodeURIComponent(hash.slice(1));
    if (!id.startsWith('setting-')) return;
    let tries = 0;
    let marked: Element | null = null;
    const t = window.setInterval(() => {
      const el = document.getElementById(id);
      if (!el && ++tries < 40) return;
      window.clearInterval(t);
      if (!el) return;
      marked = el;
      el.scrollIntoView?.({ block: 'center' });
      el.classList.add('is-found');
      el.querySelector<HTMLElement>('input, select, button')?.focus({ preventScroll: true });
    }, 100);
    return () => {
      window.clearInterval(t);
      marked?.classList.remove('is-found');
    };
  }, [hash, key]);
}

function Shell() {
  const location = useLocation();
  const [open, setOpen] = useState<'menu' | 'find' | null>(null);
  const badges = badgesFrom(useAttention());
  useSettingInView(location.hash, location.key);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key.toLowerCase() !== 'k' || !(e.metaKey || e.ctrlKey) || e.altKey || e.shiftKey) return;
      e.preventDefault();
      setOpen((o) => (o === 'find' ? null : 'find'));
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);
  return (
    <>
      <a className="skip-link" href="#main">Skip to content</a>
      <div className="ad-shell">
        <header className="ad-top">
          <div className="ad-top-bar">
            <Brand />
            <div>
              <button type="button" className="icon-btn focusable" aria-label="Find a page or setting" onClick={() => setOpen('find')}><FindIcon size={22} /></button>
              <button type="button" className="icon-btn focusable" aria-label="Menu" aria-haspopup="dialog" onClick={() => setOpen('menu')}>
                <svg width="22" height="22" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={1.9} strokeLinecap="round" aria-hidden="true"><path d="M4 7h16M4 12h16M4 17h16" /></svg>
              </button>
            </div>
          </div>
        </header>
        <aside className="ad-side">
          <Brand />
          <button type="button" className="ad-find-btn focusable" onClick={() => setOpen('find')}><FindIcon size={16} /><span>Find</span><kbd>{MAC ? '⌘K' : 'Ctrl K'}</kbd></button>
          <NavList badges={badges} />
          <Back />
        </aside>
        <main id="main" tabIndex={-1} className="ad-main" key={location.pathname.split('/')[2] ?? 'dashboard'}>
          <Suspense fallback={<Loading />}>
            <Outlet />
          </Suspense>
        </main>
      </div>
      {open === 'menu' && <Menu badges={badges} onClose={() => setOpen(null)} onFind={() => setOpen('find')} />}
      {open === 'find' && <Find onClose={() => setOpen(null)} />}
    </>
  );
}

export default function AdminLayout() {
  const { user } = useAuth();
  if (!user?.admin) return <Navigate to="/" replace />;
  return (
    <ToastProvider>
      <ConfirmProvider>
        <Shell />
      </ConfirmProvider>
    </ToastProvider>
  );
}
