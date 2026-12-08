import { useState, type FormEvent } from 'react';
import { Link, useNavigate } from 'react-router-dom';
import { usePlaylistActions, usePlaylists } from '../api/hooks';
import { Art } from '../components/Art';
import { fmtDuration } from '../lib/format';
import { usePageTitle } from '../lib/usePageTitle';

export default function Playlists() {
  const { data, isError } = usePlaylists();
  const { create } = usePlaylistActions();
  const navigate = useNavigate();
  const [name, setName] = useState('');
  usePageTitle('Playlists');
  const submit = (e: FormEvent) => {
    e.preventDefault();
    const n = name.trim();
    if (!n) return;
    create.mutate({ name: n }, { onSuccess: (p) => { setName(''); navigate(`/playlists/${p.id}`); } });
  };
  return (
    <div className="library">
      <header className="lib-head">
        <div className="lib-title"><h1>Playlists</h1></div>
        <form className="pl-new" onSubmit={submit}>
          <label className="sr-only" htmlFor="new-playlist">New playlist name</label>
          <input id="new-playlist" className="pl-input" placeholder="New playlist" value={name} onChange={(e) => setName(e.target.value)} maxLength={120} />
          <button type="submit" className="btn btn-primary focusable" disabled={!name.trim() || create.isPending}>Create</button>
        </form>
      </header>
      {isError && <p className="empty" role="alert">Couldn't load playlists.</p>}
      <div className="coll-grid">
        {data?.map((p) => (
          <Link key={p.id} to={`/playlists/${p.id}`} className="coll-tile focusable" aria-label={`${p.name}, ${p.count} items`}>
            <div className="coll-stack" aria-hidden="true">
              {p.art.slice(0, 3).map((a, i) => <Art key={i} art={a} variant="poster" showTitle={false} className={`coll-poster coll-poster-${i}`} width={240} />)}
              {p.art.length === 0 && <div className="coll-poster coll-poster-0" />}
            </div>
            <span className="card-name">{p.name}</span>
            <span className="card-sub">{p.count} items{p.durationMs ? ` · ${fmtDuration(p.durationMs)}` : ''}</span>
          </Link>
        ))}
      </div>
      {data && data.length === 0 && <p className="empty">No playlists yet. Create one, then add movies and episodes from their pages.</p>}
    </div>
  );
}
