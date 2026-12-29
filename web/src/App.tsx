import { lazy, Suspense } from 'react';
import { Navigate, Outlet, Route, Routes, useLocation } from 'react-router-dom';
import { Shell } from './components/Shell';
import { askProfileOnStart, profilePickedThisSession, startProfile, useAuth } from './lib/auth';
import Collection from './pages/Collection';
import Collections from './pages/Collections';
import Downloads from './pages/Downloads';
import Home from './pages/Home';
import Library from './pages/Library';
import LivePlayer from './pages/LivePlayer';
import LiveTv from './pages/LiveTv';
import LiveNetwork from './pages/LiveNetwork';
import Login from './pages/Login';
import Pair from './pages/Pair';
import ConfirmEmail from './pages/ConfirmEmail';
import EmailSignIn from './pages/EmailSignIn';
import Player from './pages/Player';
import { PlayerHost } from './player/PlayerHost';
import Playlist from './pages/Playlist';
import Playlists from './pages/Playlists';
import Profiles from './pages/Profiles';
import Recordings from './pages/Recordings';
import Search from './pages/Search';
import Taste from './pages/Taste';
import Tune from './pages/Tune';
import Settings from './pages/Settings';
import Person from './pages/Person';
import Title from './pages/Title';
import Watchlist from './pages/Watchlist';
import JoinParty from './pages/JoinParty';
import Category from './pages/Category';
import NewHot from './pages/NewHot';
import WhatToWatch from './pages/WhatToWatch';
import MyStuff from './pages/MyStuff';
import Requests from './pages/Requests';
import Issues from './pages/Issues';
import AlbumPage from './pages/media/AlbumPage';
import MusicPlaylistPage from './pages/media/MusicPlaylists';
import ArtistPage from './pages/media/ArtistPage';
import { MusicAlbumToRequest, MusicArtistToRequest } from './pages/media/MusicToRequest';
import AudiobookPage from './pages/media/AudiobookPage';
import BookPage from './pages/media/BookPage';
import Reader from './pages/media/Reader';
import CoursePage from './pages/Course';
import YouTube from './pages/YouTube';
import YouTubeChannel from './pages/YouTubeChannel';
import YouTubeWatch from './pages/YouTubeWatch';

const TmdbTitle = lazy(() => import('./pages/TmdbTitle'));
const AdminRoutes = lazy(() => import('./admin/routes'));
const Invite = lazy(() => import('./admin/Invite'));
const Setup = lazy(() => import('./admin/Setup'));

function RequireAuth() {
  const { token, profiles, profilesFresh } = useAuth();
  const location = useLocation();
  if (!token) return <Navigate to="/login" replace state={{ from: location.pathname + location.search }} />;
  // "Who's watching?" first when Tachyon opens, as Plex does (players and the picker itself excepted)
  const exempt = location.pathname === '/profiles' || location.pathname.startsWith('/play/') || location.pathname.startsWith('/live/') || location.pathname.startsWith('/youtube/watch/') || location.pathname.startsWith('/admin');
  // (an account with a default profile opens in it instead: lib/auth switches)
  if (!exempt && profiles.length > 0 && !profilePickedThisSession()) {
    // wait for the account's profiles as they are now: it may open straight into its default
    if (!profilesFresh || startProfile(profiles)) return null;
  }
  if (!exempt && profiles.length > 0 && askProfileOnStart() && !profilePickedThisSession() && !startProfile(profiles)) {
    return <Navigate to="/profiles" replace state={{ next: location.pathname + location.search }} />;
  }
  return <Outlet />;
}

export default function App() {
  return (
    <>
    <Routes>
      <Route path="/login" element={<Login />} />
      <Route path="/setup" element={<Suspense fallback={null}><Setup /></Suspense>} />
      <Route path="/confirm-email" element={<ConfirmEmail />} />
      <Route path="/email-sign-in" element={<EmailSignIn />} />
      <Route path="/invite/:code" element={<Suspense fallback={null}><Invite /></Suspense>} />
      <Route element={<RequireAuth />}>
        <Route path="/profiles" element={<Profiles />} />
        <Route path="/taste" element={<Taste />} />
        <Route path="/admin/*" element={<Suspense fallback={null}><AdminRoutes /></Suspense>} />
        <Route element={<Shell />}>
          <Route index element={<Home />} />
          <Route path="library/:id" element={<Library />} />
          <Route path="title/:id" element={<Title />} />
          <Route path="tmdb/:media/:id" element={<Suspense fallback={null}><TmdbTitle /></Suspense>} />
          <Route path="people/:id" element={<Person />} />
          <Route path="album/:id" element={<AlbumPage />} />
          <Route path="music/playlist/:id" element={<MusicPlaylistPage />} />
          <Route path="artist/:id" element={<ArtistPage />} />
          <Route path="music/request/artist/:mbid" element={<MusicArtistToRequest />} />
          <Route path="music/request/album/:mbid" element={<MusicAlbumToRequest />} />
          <Route path="course/:id" element={<CoursePage />} />
          <Route path="book/:id" element={<BookPage />} />
          <Route path="listen/:id" element={<AudiobookPage />} />
          <Route path="read/:id" element={<Reader />} />
          <Route path="search" element={<Search />} />
          <Route path="collections" element={<Collections />} />
          <Route path="collections/:id" element={<Collection />} />
          <Route path="watchlist" element={<Watchlist />} />
          <Route path="party" element={<JoinParty />} />
          <Route path="party/:code" element={<JoinParty />} />
          <Route path="new" element={<NewHot />} />
          <Route path="what-to-watch" element={<WhatToWatch />} />
          <Route path="category/:id" element={<Category />} />
          <Route path="mine" element={<MyStuff />} />
          <Route path="downloads" element={<Downloads />} />
          <Route path="requests" element={<Requests />} />
          <Route path="issues" element={<Issues />} />
          <Route path="playlists" element={<Playlists />} />
          <Route path="playlists/:id" element={<Playlist />} />
          <Route path="settings" element={<Settings />} />
          <Route path="pair" element={<Pair />} />
          <Route path="play/:id" element={<Player />} />
          <Route path="live" element={<LiveTv />} />
          <Route path="live/network/:id" element={<LiveNetwork />} />
          <Route path="live/:id" element={<LivePlayer />} />
          <Route path="recordings" element={<Recordings />} />
          <Route path="tune" element={<Tune />} />
          <Route path="youtube" element={<YouTube />} />
          <Route path="youtube/channel/:id" element={<YouTubeChannel />} />
          <Route path="youtube/watch/:id" element={<YouTubeWatch />} />
        </Route>
      </Route>
      <Route path="*" element={<Navigate to="/" replace />} />
    </Routes>
    <PlayerHost />
    </>
  );
}
