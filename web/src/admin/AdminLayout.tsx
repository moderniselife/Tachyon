import { Suspense } from 'react';
import { Link, NavLink, Navigate, Outlet, useLocation } from 'react-router-dom';
import { Logo, IconBack } from '../components/Icons';
import { useAuth } from '../lib/auth';
import { IAbout, IChart, IClock, ICog, IDash, ILibrary, IPlay, IServer, ISliders, ITerminal, IUsers } from './icons';
import { ToastProvider } from './toast';
import { ConfirmProvider, Loading } from './ui';
import './admin.css';

const NAV = [
  { to: '/admin', label: 'Dashboard', icon: <IDash />, end: true },
  { to: '/admin/now-playing', label: 'Now Playing', icon: <IPlay /> },
  { to: '/admin/activity', label: 'Activity', icon: <IChart /> },
  { to: '/admin/libraries', label: 'Libraries', icon: <ILibrary /> },
  { to: '/admin/collections', label: 'Collections', icon: <ILibrary /> },
  { to: '/admin/sources', label: 'Sources', icon: <IServer /> },
  { to: '/admin/users', label: 'Users & Invites', icon: <IUsers /> },
  { to: '/admin/playback', label: 'Playback', icon: <ISliders /> },
  { to: '/admin/livetv', label: 'Live TV', icon: <IServer /> },
  { to: '/admin/channels', label: 'Channels', icon: <IPlay /> },
  { to: '/admin/health', label: 'Health', icon: <IChart /> },
  { to: '/admin/tasks', label: 'Scheduled Tasks', icon: <IClock /> },
  { to: '/admin/logs', label: 'Logs', icon: <ITerminal /> },
  { to: '/admin/ai', label: 'AI', icon: <ISliders /> },
  { to: '/admin/review', label: 'Review', icon: <IChart /> },
  { to: '/admin/languages', label: 'Languages', icon: <ISliders /> },
  { to: '/admin/copies', label: 'Copies', icon: <IServer /> },
  { to: '/admin/duplicates', label: 'Duplicates', icon: <ILibrary /> },
  { to: '/admin/charts', label: 'Top 10 charts', icon: <IChart /> },
  { to: '/admin/requests', label: 'Requests', icon: <IUsers /> },
  { to: '/admin/indexers', label: 'Indexers', icon: <IServer /> },
  { to: '/admin/downloads', label: 'Downloads', icon: <IServer /> },
  { to: '/admin/playlist-import', label: 'Playlist import', icon: <IPlay /> },
  { to: '/admin/notifications', label: 'Notifications', icon: <IUsers /> },
  { to: '/admin/automation', label: 'Automation', icon: <ISliders /> },
  { to: '/admin/trakt', label: 'Trakt', icon: <IChart /> },
  { to: '/admin/plex', label: 'Plex account', icon: <IServer /> },
  { to: '/admin/plex-history', label: 'Plex history', icon: <IClock /> },
  { to: '/admin/youtube', label: 'YouTube', icon: <IPlay /> },
  { to: '/admin/remote', label: 'Remote access', icon: <IServer /> },
  { to: '/admin/settings', label: 'Settings', icon: <ICog /> },
  { to: '/admin/about', label: 'About', icon: <IAbout /> },
];

export default function AdminLayout() {
  const { user } = useAuth();
  const location = useLocation();
  if (!user?.admin) return <Navigate to="/" replace />;
  return (
    <ToastProvider>
      <ConfirmProvider>
        <a className="skip-link" href="#main">Skip to content</a>
        <div className="ad-shell">
          <aside className="ad-side">
            <Link to="/admin" className="ad-brand focusable" aria-label="Tachyon admin">
              <Logo size={26} />
              <span>Tachyon</span>
              <em>Admin</em>
            </Link>
            <nav aria-label="Admin sections" className="ad-nav">
              {NAV.map((n) => (
                <NavLink key={n.to} to={n.to} end={n.end} className="ad-nav-link focusable">
                  {n.icon}
                  <span>{n.label}</span>
                </NavLink>
              ))}
            </nav>
            <Link to="/" className="ad-back focusable"><IconBack size={18} />Back to Tachyon</Link>
          </aside>
          <main id="main" tabIndex={-1} className="ad-main" key={location.pathname.split('/')[2] ?? 'dashboard'}>
            <Suspense fallback={<Loading />}>
              <Outlet />
            </Suspense>
          </main>
        </div>
      </ConfirmProvider>
    </ToastProvider>
  );
}
