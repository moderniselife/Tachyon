import { useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { api } from '../../api/client';
import { usePageTitle } from '../../lib/usePageTitle';
import { useAct, useAdminUsers } from '../api';
import { parseLimit } from '../playlistImport';
import { Async, Card, Field, PageHeader, Toggle } from '../ui';

interface Options { enabled: boolean; dailyLimit: number; maxTracks: number; syncHours: number }

const KEY = ['admin', 'playlist-import'];

function NumberField({ label, hint, value, min, max, onSave }: { label: string; hint: string; value: number; min: number; max: number; onSave: (n: number) => void }) {
  const [text, setText] = useState(String(value));
  const n = parseLimit(text, min, max);
  return (
    <Field label={label} hint={hint} error={n === undefined || n === null ? `A whole number from ${min} to ${max}.` : null}>
      <input className="field ad-input" inputMode="numeric" value={text} onChange={(e) => setText(e.target.value)} onBlur={() => { if (n !== undefined && n !== null && n !== value) onSave(n); }} />
    </Field>
  );
}

function UserLimit({ id, name, value }: { id: string; name: string; value: number | null }) {
  const save = useAct((limit: number | null) => api.put(`/admin/users/${id}/playlist-import-limit`, { limit }), [['admin', 'users']], 'Saved.');
  const [text, setText] = useState(value === null ? '' : String(value));
  const n = parseLimit(text, 0, 100000);
  return (
    <li className="ad-user-limit">
      <Field label={name} error={n === undefined ? 'A whole number from 0 to 100000, or empty for the server\'s default.' : null}>
        <input
          className="field ad-input"
          inputMode="numeric"
          placeholder="Server default"
          value={text}
          onChange={(e) => setText(e.target.value)}
          onBlur={() => { if (n !== undefined && n !== value) save.mutate(n); }}
        />
      </Field>
    </li>
  );
}

export default function PlaylistImportAdmin() {
  usePageTitle('Playlist import');
  const q = useQuery({ queryKey: KEY, queryFn: ({ signal }) => api.get<Options>('/admin/playlist-import', undefined, signal) });
  const users = useAdminUsers();
  const save = useAct((o: Partial<Options>) => api.put('/admin/playlist-import', o), [KEY, ['music', 'imports']], 'Saved.');
  return (
    <>
      <PageHeader
        title="Playlist import"
        subtitle="People paste a YouTube playlist link and the server builds a music playlist: songs you have go in at once, the rest are requested through SchroDrive and join the playlist when they arrive."
      />
      <Async q={q}>
        {(d) => (
          <>
            <Card title="Server-wide">
              <Toggle checked={d.enabled} onChange={(v) => save.mutate({ enabled: v })} label="Allow playlist imports" />
              <NumberField label="Songs a person may request a day" hint="Counted over the last 24 hours. A longer playlist isn't refused: the rest waits and is requested automatically over the next days." value={d.dailyLimit} min={0} max={100000} onSave={(n) => save.mutate({ dailyLimit: n })} />
              <NumberField label="Longest playlist" hint="Songs taken from one playlist; any more are left out and the person is told." value={d.maxTracks} min={1} max={10000} onSave={(n) => save.mutate({ maxTracks: n })} />
              <NumberField label="Check followed playlists every (hours)" hint="Playlists set to follow their source are read again this often." value={d.syncHours} min={1} max={168} onSave={(n) => save.mutate({ syncHours: n })} />
            </Card>
            <Card title="Per person">
              <p className="ad-muted">Leave empty to use the server-wide number. 0 stops that person's imports from requesting anything.</p>
              <Async q={users}>
                {(list) => <ul className="ad-user-limits">{list.map((u) => <UserLimit key={`${u.id}-${u.playlistImportLimit ?? ''}`} id={u.id} name={u.name} value={u.playlistImportLimit ?? null} />)}</ul>}
              </Async>
            </Card>
          </>
        )}
      </Async>
    </>
  );
}
