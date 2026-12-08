import { lazy, Suspense } from 'react';
import { Navigate, Outlet, Route, Routes, useLocation } from 'react-router-dom';
import { Shell } from './components/Shell';
import { useAuth } from './lib/auth';
import Collection from './pages/Collection';
import Collections from './pages/Collections';
import Home from './pages/Home';
import Library from './pages/Library';
import Login from './pages/Login';
import Player from './pages/Player';
import Playlist from './pages/Playlist';
import Playlists from './pages/Playlists';
import Profiles from './pages/Profiles';
import Search from './pages/Search';
import Settings from './pages/Settings';
import Title from './pages/Title';
import Watchlist from './pages/Watchlist';

const AdminRoutes = lazy(() => import('./admin/routes'));
const Invite = lazy(() => import('./admin/Invite'));

function RequireAuth() {
  const { token } = useAuth();
  const location = useLocation();
  if (!token) return <Navigate to="/login" replace state={{ from: location.pathname + location.search }} />;
  return <Outlet />;
}

export default function App() {
  return (
    <Routes>
      <Route path="/login" element={<Login />} />
      <Route path="/invite/:code" element={<Suspense fallback={null}><Invite /></Suspense>} />
      <Route element={<RequireAuth />}>
        <Route path="/profiles" element={<Profiles />} />
        <Route path="/admin/*" element={<Suspense fallback={null}><AdminRoutes /></Suspense>} />
        <Route element={<Shell />}>
          <Route index element={<Home />} />
          <Route path="library/:id" element={<Library />} />
          <Route path="title/:id" element={<Title />} />
          <Route path="search" element={<Search />} />
          <Route path="collections" element={<Collections />} />
          <Route path="collections/:id" element={<Collection />} />
          <Route path="watchlist" element={<Watchlist />} />
          <Route path="playlists" element={<Playlists />} />
          <Route path="playlists/:id" element={<Playlist />} />
          <Route path="settings" element={<Settings />} />
          <Route path="play/:id" element={<Player />} />
        </Route>
      </Route>
      <Route path="*" element={<Navigate to="/" replace />} />
    </Routes>
  );
}
