import { useRef, useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { api } from '../../api/client';
import { usePageTitle } from '../../lib/usePageTitle';
import { useAct } from '../api';
import { Async, Card, Field, PageHeader, Pill, Toggle } from '../ui';

interface Options {
  enabled: boolean;
  allowRestricted: boolean;
  allowWithoutAccount: boolean;
  maxHeight: number;
  markWatchedServer: boolean;
}

interface Status {
  options: Options;
  serverAccount: { checkedAt?: string | null; error?: string | null; linkedAt: string } | null;
  profilesSignedIn: number;
  ytdlp: { ready: boolean; version?: string | null; jsRuntime?: string | null; path?: string | null; error?: string | null };
  sessions: { id: string; profile: number; live: boolean; idleSecs: number }[];
}

const KEY = ['admin', 'youtube'];

export default function YouTubeAdmin() {
  usePageTitle('YouTube');
  const q = useQuery({ queryKey: KEY, queryFn: ({ signal }) => api.get<Status>('/admin/youtube', undefined, signal) });
  const save = useAct((o: Partial<Options>) => api.put('/admin/youtube', o), [KEY, ['youtube']], 'Saved.');
  const link = useAct((cookies: string) => api.post('/admin/youtube/account', { cookies }), [KEY, ['youtube']], "Signed in: everyone without their own YouTube sign-in uses this account.");
  const unlink = useAct(() => api.del('/admin/youtube/account'), [KEY, ['youtube']], 'Signed out.');
  const update = useAct(() => api.post('/admin/youtube/update'), [KEY], 'Checked for a newer yt-dlp.');
  const [text, setText] = useState('');
  const file = useRef<HTMLInputElement>(null);
  return (
    <>
      <PageHeader
        title="YouTube"
        subtitle="Watch YouTube through Tachyon. yt-dlp finds the videos and the server plays them, so they work on every Tachyon app. Each profile signs in with its own YouTube account in Settings, or you can sign in once here for everyone."
      />
      <Async q={q}>
        {(d) => (
          <>
            <Card title="Options">
              <Toggle checked={d.options.enabled} onChange={(v) => save.mutate({ enabled: v })} label="YouTube on this server" />
              <Toggle checked={d.options.allowWithoutAccount} onChange={(v) => save.mutate({ allowWithoutAccount: v })} label="Allow watching without a YouTube sign-in" description="Search and play public videos with no account. YouTube often asks for a sign-in from servers, so this works less reliably." />
              <Toggle checked={d.options.allowRestricted} onChange={(v) => save.mutate({ allowRestricted: v })} label="Allow profiles with a rating limit" description="YouTube has no ratings Tachyon can check, so it's off for kids' profiles unless you allow it." />
              <Field label="Best picture" hint="YouTube's widely playable H.264 goes up to 1080p.">
                <select className="ad-input focusable" value={d.options.maxHeight} onChange={(e) => save.mutate({ maxHeight: Number(e.target.value) })}>
                  {[1080, 720, 480, 360].map((h) => <option key={h} value={h}>{h}p</option>)}
                </select>
              </Field>
            </Card>
            <Card title="Account for everyone">
              {d.serverAccount ? (
                <>
                  <Toggle checked={d.options.markWatchedServer} onChange={(v) => save.mutate({ markWatchedServer: v })} label="Add what's watched to this account's YouTube history" description="Everyone using this account shares one YouTube history and its recommendations. Profiles with their own sign-in choose for themselves in Settings › YouTube." />
                  <p>Signed in since {new Date(d.serverAccount.linkedAt).toLocaleString()}. Profiles without their own sign-in use this account ({d.profilesSignedIn} {d.profilesSignedIn === 1 ? 'profile has' : 'profiles have'} their own).</p>
                  {d.serverAccount.error && <Pill tone="bad">{d.serverAccount.error}</Pill>}
                  <div className="ad-form-actions">
                    <button type="button" className="btn focusable" disabled={unlink.isPending} onClick={() => unlink.mutate()}>Sign out</button>
                  </div>
                </>
              ) : (
                <p>No server account. Profiles sign in with their own YouTube cookies in Settings › YouTube ({d.profilesSignedIn} {d.profilesSignedIn === 1 ? 'has' : 'have'} so far).</p>
              )}
              <form className="ad-form" onSubmit={(e) => { e.preventDefault(); link.mutate(text, { onSuccess: () => setText('') }); }}>
                <Field label={d.serverAccount ? 'Replace with other cookies' : 'Sign in with cookies'} hint="Export youtube.com cookies from a private browser window signed in to a spare Google account (cookies.txt, or Cookie-Editor JSON), then close the window without signing out. They stay on this server and are never shown again.">
                  <textarea className="ad-input yt-cookies focusable" rows={4} value={text} onChange={(e) => setText(e.target.value)} spellCheck={false} autoComplete="off" placeholder="Paste cookies here" />
                </Field>
                <input ref={file} type="file" accept=".txt,.json,text/plain,application/json" hidden onChange={async (e) => { const f = e.target.files?.[0]; e.target.value = ''; if (f && f.size < 200_000) setText(await f.text()); }} />
                <div className="ad-form-actions">
                  <button type="submit" className="btn btn-primary focusable" disabled={!text.trim() || link.isPending}>{link.isPending ? 'Checking with YouTube…' : 'Sign in'}</button>
                  <button type="button" className="btn focusable" onClick={() => file.current?.click()}>Choose file</button>
                </div>
              </form>
            </Card>
            <Card title="yt-dlp">
              <p>
                {d.ytdlp.ready ? <Pill tone="ok">Version {d.ytdlp.version}</Pill> : <Pill tone="warn">{d.ytdlp.error ?? 'Not downloaded yet'}</Pill>}{' '}
                {d.ytdlp.jsRuntime ? <Pill tone="ok">JavaScript: {d.ytdlp.jsRuntime}</Pill> : <Pill tone="warn">No Deno or Node 20+: some videos won't play</Pill>}
              </p>
              <p className="ad-muted">Kept in Tachyon's tools folder and updated daily, since YouTube changes often.{d.ytdlp.path ? ` ${d.ytdlp.path}` : ''}</p>
              <div className="ad-form-actions">
                <button type="button" className="btn focusable" disabled={update.isPending} onClick={() => update.mutate()}>{update.isPending ? 'Updating…' : 'Update now'}</button>
              </div>
            </Card>
            <Card title="Playing now">
              {d.sessions.length === 0 ? <p className="ad-muted">Nothing from YouTube is playing.</p> : (
                <ul>{d.sessions.map((s) => <li key={s.id}>Profile {s.profile}{s.live ? ' (live)' : ''}, last fetch {s.idleSecs} s ago</li>)}</ul>
              )}
            </Card>
          </>
        )}
      </Async>
    </>
  );
}
