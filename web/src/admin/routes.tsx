import { lazy } from 'react';
import { Route, Routes } from 'react-router-dom';
import AdminLayout from './AdminLayout';

const Dashboard = lazy(() => import('./pages/Dashboard'));
const NowPlaying = lazy(() => import('./pages/NowPlaying'));
const Activity = lazy(() => import('./pages/Activity'));
const Libraries = lazy(() => import('./pages/Libraries'));
const Collections = lazy(() => import('./pages/Collections'));
const Sources = lazy(() => import('./pages/Sources'));
const Users = lazy(() => import('./pages/Users'));
const Playback = lazy(() => import('./pages/Playback'));
const Tasks = lazy(() => import('./pages/Tasks'));
const Logs = lazy(() => import('./pages/Logs'));
const Settings = lazy(() => import('./pages/Settings'));
const ServerSettings = lazy(() => import('./pages/ServerSettings'));
const AI = lazy(() => import('./pages/AI'));
const Review = lazy(() => import('./pages/Review'));
const Languages = lazy(() => import('./pages/Languages'));
const Copies = lazy(() => import('./pages/Copies'));
const Duplicates = lazy(() => import('./pages/Duplicates'));
const Downloads = lazy(() => import('./pages/Downloads'));
const Indexers = lazy(() => import('./pages/Indexers'));
const Requests = lazy(() => import('./pages/Requests'));
const Notifications = lazy(() => import('./pages/Notifications'));
const Automation = lazy(() => import('./pages/Automation'));
const Trakt = lazy(() => import('./pages/Trakt'));
const PlexHistory = lazy(() => import('./pages/PlexHistory'));
const YouTubeAdmin = lazy(() => import('./pages/YouTube'));
const ChartsAdmin = lazy(() => import('./pages/Charts'));
const PlaylistImportAdmin = lazy(() => import('./pages/PlaylistImport'));
const PlexFriends = lazy(() => import('./pages/PlexFriends'));
const LiveTvAdmin = lazy(() => import('./pages/LiveTv'));
const Channels = lazy(() => import('./pages/Channels'));
const ChannelEditor = lazy(() => import('./pages/ChannelEdit'));
const Health = lazy(() => import('./pages/Health'));
const PlaybackErrors = lazy(() => import('./pages/PlaybackErrors'));
const Remote = lazy(() => import('./pages/Remote'));
const About = lazy(() => import('./pages/About'));

/** Mounted at /admin/* (lazily: none of this ships to people who never open the admin panel). */
export default function AdminRoutes() {
  return (
    <Routes>
      <Route element={<AdminLayout />}>
        <Route index element={<Dashboard />} />
        <Route path="now-playing" element={<NowPlaying />} />
        <Route path="activity" element={<Activity />} />
        <Route path="libraries" element={<Libraries />} />
        <Route path="collections" element={<Collections />} />
        <Route path="sources" element={<Sources />} />
        <Route path="users" element={<Users />} />
        <Route path="playback" element={<Playback />} />
        <Route path="tasks" element={<Tasks />} />
        <Route path="logs" element={<Logs />} />
        <Route path="settings" element={<Settings />} />
        <Route path="server-settings" element={<ServerSettings />} />
        <Route path="ai" element={<AI />} />
        <Route path="review" element={<Review />} />
        <Route path="languages" element={<Languages />} />
        <Route path="copies" element={<Copies />} />
        <Route path="duplicates" element={<Duplicates />} />
        <Route path="downloads" element={<Downloads />} />
        <Route path="indexers" element={<Indexers />} />
        <Route path="requests" element={<Requests />} />
        <Route path="notifications" element={<Notifications />} />
        <Route path="automation" element={<Automation />} />
        <Route path="trakt" element={<Trakt />} />
        <Route path="plex-history" element={<PlexHistory />} />
        <Route path="youtube" element={<YouTubeAdmin />} />
        <Route path="charts" element={<ChartsAdmin />} />
        <Route path="playlist-import" element={<PlaylistImportAdmin />} />
        <Route path="plex" element={<PlexFriends />} />
        <Route path="livetv" element={<LiveTvAdmin />} />
        <Route path="channels" element={<Channels />} />
        <Route path="channels/:id" element={<ChannelEditor />} />
        <Route path="health" element={<Health />} />
        <Route path="playback-errors" element={<PlaybackErrors />} />
        <Route path="remote" element={<Remote />} />
        <Route path="about" element={<About />} />
        <Route path="*" element={<Dashboard />} />
      </Route>
    </Routes>
  );
}
