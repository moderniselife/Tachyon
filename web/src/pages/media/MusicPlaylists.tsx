import { useState } from 'react';
import { Link, useNavigate, useParams } from 'react-router-dom';
import { mediaUrl } from '../../api/client';
import {
  moved,
  useAddToMusicPlaylist,
  useCreateMusicPlaylist,
  useDeleteMusicPlaylist,
  useMusicPlaylist,
  useMusicPlaylists,
  useRemoveFromMusicPlaylist,
  useRenameMusicPlaylist,
  useReorderMusicPlaylist,
} from '../../api/musicPlaylists';
import type { MusicPlaylistCard } from '../../api/types';
import { ImportRow, PlaylistImport } from './PlaylistImport';
import { useImports } from '../../api/playlistImport';
import { Menu } from '../../components/Menu';
import { IconBack, IconChevronDown, IconClose, IconMusic, IconPlay, IconPlus, IconShuffle, IconUp } from '../../components/Icons';
import { fmtClock, fmtDuration } from '../../lib/format';
import { useMusicPlayer } from '../../lib/musicPlayer';
import { usePageTitle } from '../../lib/usePageTitle';

/** Up to four album covers as a mosaic. */
export function PlaylistCover({ covers, size }: { covers: string[]; size?: number }) {
  const style = size ? { width: size, height: size } : undefined;
  if (covers.length === 0) return <span className="mpl-cover is-empty" style={style} aria-hidden="true"><IconMusic size={28} /></span>;
  const shown = covers.length >= 4 ? covers.slice(0, 4) : covers.slice(0, 1);
  return (
    <span className={`mpl-cover ${shown.length === 4 ? 'is-mosaic' : ''}`} style={style} aria-hidden="true">
      {shown.map((c) => <img key={c} src={mediaUrl(c) ?? undefined} alt="" loading="lazy" />)}
    </span>
  );
}

export function PlaylistTile({ p }: { p: MusicPlaylistCard }) {
  return (
    <Link to={`/music/playlist/${p.id}`} className="card card-poster card-square has-caption" aria-label={p.name}>
      <span className="card-art"><PlaylistCover covers={p.covers} /></span>
      <span className="card-name">{p.name}</span>
      <span className="card-sub">{p.trackCount} {p.trackCount === 1 ? 'track' : 'tracks'}</span>
    </Link>
  );
}

/** The Playlists tab of a music library. */
export function PlaylistsTab() {
  const list = useMusicPlaylists();
  const create = useCreateMusicPlaylist();
  const [name, setName] = useState('');
  return (
    <>
      <form
        className="mpl-new"
        onSubmit={(e) => {
          e.preventDefault();
          if (name.trim()) create.mutate({ name: name.trim() }, { onSuccess: () => setName('') });
        }}
      >
        <label className="sr-only" htmlFor="mpl-name">New playlist name</label>
        <input id="mpl-name" className="pl-input focusable" placeholder="New playlist" value={name} onChange={(e) => setName(e.target.value)} maxLength={120} />
        <button type="submit" className="btn focusable" disabled={!name.trim() || create.isPending}><IconPlus size={14} /> Create</button>
      </form>
      <PlaylistImport />
      {list.data && list.data.items.length === 0 && <p className="empty">No playlists yet. Create one here, or add tracks from an album with the + menu.</p>}
      <div className="grid grid-square">{list.data?.items.map((p) => <PlaylistTile key={p.id} p={p} />)}</div>
    </>
  );
}

/** "Add to playlist" for one or more tracks: existing playlists, or a new one. */
export function AddToPlaylist({ trackIds, label }: { trackIds: string[]; label: string }) {
  const list = useMusicPlaylists();
  const add = useAddToMusicPlaylist();
  const create = useCreateMusicPlaylist();
  return (
    <Menu
      heading="Add to playlist"
      items={[
        ...(list.data?.items ?? []).map((p) => ({ key: p.id, label: p.name, onSelect: () => add.mutate({ id: p.id, trackIds }) })),
        {
          key: '__new',
          label: 'New playlist…',
          onSelect: () => {
            const name = window.prompt('Playlist name')?.trim();
            if (name) create.mutate({ name, trackIds });
          },
        },
      ]}
      button={({ props }) => <button type="button" className="mp-btn track-add focusable" aria-label={label} {...props}><IconPlus size={16} /></button>}
    />
  );
}

/** The same menu as a full button, for whole albums. */
export function AddToPlaylistButton({ trackIds }: { trackIds: string[] }) {
  const list = useMusicPlaylists();
  const add = useAddToMusicPlaylist();
  const create = useCreateMusicPlaylist();
  return (
    <Menu
      heading="Add to playlist"
      items={[
        ...(list.data?.items ?? []).map((p) => ({ key: p.id, label: p.name, onSelect: () => add.mutate({ id: p.id, trackIds }) })),
        { key: '__new', label: 'New playlist…', onSelect: () => { const name = window.prompt('Playlist name')?.trim(); if (name) create.mutate({ name, trackIds }); } },
      ]}
      button={({ props }) => <button type="button" className="btn focusable" {...props}><IconPlus size={16} />Add to playlist</button>}
    />
  );
}

export default function MusicPlaylistPage() {
  const { id = '' } = useParams();
  const nav = useNavigate();
  const q = useMusicPlaylist(id);
  const player = useMusicPlayer();
  const remove = useRemoveFromMusicPlaylist();
  const reorder = useReorderMusicPlaylist();
  const rename = useRenameMusicPlaylist();
  const del = useDeleteMusicPlaylist();
  const imports = useImports();
  const imported = imports.data?.imports.find((i) => i.playlistId === id);
  const [editing, setEditing] = useState<string | null>(null);
  usePageTitle(q.data?.name ?? 'Playlist');
  if (q.isError) return <div className="page-error" role="alert"><p>Couldn't load this playlist.</p><Link className="btn focusable" to="/">Home</Link></div>;
  const p = q.data;
  if (!p) return <div className="album-page" aria-busy="true" />;
  const ids = p.items.map((i) => i.itemId);
  const move = (from: number, to: number) => reorder.mutate({ id, itemIds: moved(ids, from, to) });
  return (
    <div className="album-page">
      <button type="button" className="back-link focusable" onClick={() => nav(-1)}><IconBack size={18} /> Back</button>
      <header className="album-head">
        <span className="album-cover"><PlaylistCover covers={p.covers} /></span>
        <div className="album-info">
          {editing === null ? (
            <h1>{p.name}</h1>
          ) : (
            <form onSubmit={(e) => { e.preventDefault(); if (editing.trim()) rename.mutate({ id, name: editing.trim() }, { onSuccess: () => setEditing(null) }); }}>
              <label className="sr-only" htmlFor="mpl-rename">Playlist name</label>
              <input id="mpl-rename" className="pl-input focusable mpl-rename" value={editing} onChange={(e) => setEditing(e.target.value)} maxLength={120} autoFocus onBlur={() => setEditing(null)} />
            </form>
          )}
          <p className="album-sub">Playlist · {p.trackCount} {p.trackCount === 1 ? 'track' : 'tracks'}{p.durationMs ? ` · ${fmtDuration(p.durationMs)}` : ''}</p>
          <div className="tp-actions">
            <button type="button" className="btn btn-primary focusable" disabled={!p.items.length} onClick={() => void player.play({ playlistId: id })}><IconPlay size={16} /> Play</button>
            <button type="button" className="btn focusable" disabled={!p.items.length} onClick={() => void player.play({ playlistId: id, shuffle: true })}><IconShuffle size={16} /> Shuffle</button>
            <button type="button" className="btn focusable" onClick={() => setEditing(p.name)}>Rename</button>
            <button type="button" className="btn focusable" onClick={() => { if (window.confirm(`Delete “${p.name}”?`)) del.mutate(id, { onSuccess: () => nav(-1) }); }}>Delete</button>
          </div>
        </div>
      </header>
      {imported && <ul className="mpl-imports"><ImportRow i={imported} /></ul>}
      {(p.waiting ?? 0) > 0 && (
        <p className="empty" role="status">{p.waiting} {p.waiting === 1 ? 'song is' : 'songs are'} still on the way. {p.waiting === 1 ? 'It' : 'They'} will appear here by themselves, in place, when {p.waiting === 1 ? 'it arrives' : 'they arrive'}.</p>
      )}
      {p.items.length === 0 ? (
        <p className="empty">This playlist is empty. Add tracks from an album page with the + button.</p>
      ) : (
        <ol className="tracklist">
          {p.items.map((t, i) => {
            const isCurrent = player.current?.id === t.id;
            return (
              <li key={t.itemId} className={`track ${isCurrent ? 'is-current' : ''}`}>
                <button type="button" className="track-num focusable" aria-label={`Play ${t.title}`} onClick={() => void player.play({ playlistId: id, startTrackId: t.id })}>
                  <span className="tn-n">{isCurrent && player.playing ? '♪' : i + 1}</span>
                  <IconPlay size={14} className="tn-play" />
                </button>
                <span className="track-text"><span className="track-title">{t.title}</span><span className="track-artist">{t.artist} · <Link className="focusable" to={`/album/${t.albumId}`}>{t.album}</Link></span></span>
                <span className="track-time">{t.durationMs ? fmtClock(t.durationMs) : ''}</span>
                <span className="mpl-row-actions">
                  <button type="button" className="mp-btn focusable" aria-label={`Move ${t.title} up`} disabled={i === 0 || reorder.isPending} onClick={() => move(i, i - 1)}><IconUp size={16} /></button>
                  <button type="button" className="mp-btn focusable" aria-label={`Move ${t.title} down`} disabled={i === p.items.length - 1 || reorder.isPending} onClick={() => move(i, i + 1)}><IconChevronDown size={16} /></button>
                  <button type="button" className="mp-btn focusable" aria-label={`Remove ${t.title}`} onClick={() => remove.mutate({ id, itemId: t.itemId })}><IconClose size={16} /></button>
                </span>
              </li>
            );
          })}
        </ol>
      )}
    </div>
  );
}
