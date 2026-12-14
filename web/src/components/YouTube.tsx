import { useRef, useState, type ChangeEvent, type ReactNode } from 'react';
import { Link } from 'react-router-dom';
import { fmtAgo, fmtDuration, fmtViews, useYouTubeLink, useYouTubePrefs, useYouTubeStatus, useYouTubeUnlink, type YtStatus, type YtVideoItem } from '../api/youtube';

export const watchHref = (id: string) => `/youtube/watch/${id}`;

/** A 16:9 video card: thumbnail with length and progress, title, channel and views. */
export function YtCard({ item, wide = false }: { item: YtVideoItem; wide?: boolean }) {
  const len = item.live ? 'LIVE' : fmtDuration(item.duration);
  const progress = item.positionS && item.duration && !item.finished ? Math.min(1, item.positionS / item.duration) : item.finished ? 1 : 0;
  const meta = [item.channel, fmtViews(item.viewCount), fmtAgo(item.timestamp)].filter(Boolean);
  return (
    <Link to={watchHref(item.id)} className={`card card-land yt-card ${wide ? 'yt-card-wide' : ''}`} aria-label={`${item.title}${item.channel ? `, ${item.channel}` : ''}${len ? `, ${len}` : ''}`}>
      <div className="card-art yt-thumb">
        <img src={item.thumbnail} alt="" loading="lazy" decoding="async" referrerPolicy="no-referrer" />
        {len && <span className={`yt-len ${item.live ? 'is-live' : ''}`}>{len}</span>}
        {progress > 0 && (
          <div className="pbar" aria-hidden="true">
            <i style={{ width: `${Math.round(progress * 100)}%` }} />
          </div>
        )}
      </div>
      <span className="card-name yt-title">{item.title}</span>
      {meta.length > 0 && <span className="yt-meta">{meta.join(' · ')}</span>}
    </Link>
  );
}

export function YtGrid({ items, empty }: { items: YtVideoItem[]; empty?: ReactNode }) {
  if (items.length === 0) return <p className="yt-empty">{empty ?? 'Nothing here yet.'}</p>;
  return <div className="yt-grid">{items.map((v) => <YtCard key={v.id} item={v} />)}</div>;
}

export function YtGridSkeleton({ n = 12 }: { n?: number }) {
  return (
    <div className="yt-grid" aria-hidden="true">
      {Array.from({ length: n }, (_, i) => (
        <div key={i} className="card card-land yt-card">
          <div className="card-art yt-thumb skel" />
          <span className="skel yt-skel-line" />
          <span className="skel yt-skel-line yt-skel-short" />
        </div>
      ))}
    </div>
  );
}

/** What a sign-in covers, in a sentence. */
export function accountLine(s: YtStatus): string {
  if (s.account === 'profile') return 'Signed in to YouTube with your own account.';
  if (s.account === 'server') return "Using this server's YouTube account. Sign in with your own to see your subscriptions and history.";
  return 'Not signed in to YouTube.';
}

/**
 * Signing in to YouTube: cookies exported from a browser (yt-dlp's only way in), pasted or picked
 * as a file. Shown in Settings and on the YouTube page when a sign-in is needed.
 */
export function YouTubeSignIn({ compact = false }: { compact?: boolean }) {
  const status = useYouTubeStatus();
  const link = useYouTubeLink();
  const unlink = useYouTubeUnlink();
  const prefs = useYouTubePrefs();
  const [text, setText] = useState('');
  const [replacing, setReplacing] = useState(false);
  const file = useRef<HTMLInputElement>(null);
  const s = status.data;
  if (!s) return null;
  if (!s.enabled) return <p className="set-note">YouTube is turned off on this server.</p>;

  const pick = async (e: ChangeEvent<HTMLInputElement>) => {
    const f = e.target.files?.[0];
    e.target.value = '';
    if (!f) return;
    if (f.size > 200_000) {
      setText('');
      return;
    }
    setText(await f.text());
  };
  const submit = () => {
    if (!text.trim()) return;
    link.mutate(text, { onSuccess: () => { setText(''); setReplacing(false); } });
  };

  const form = (
    <div className="yt-signin-form">
      <ol className="yt-steps">
        <li>On a computer, open a private (incognito) window, go to youtube.com and sign in. A spare Google account is safest: YouTube can flag accounts used this way.</li>
        <li>Export the youtube.com cookies with a cookies.txt browser extension (such as “Get cookies.txt LOCALLY”), or as JSON with Cookie-Editor.</li>
        <li>Close the private window without signing out (signing out ends the cookies), then add the file here.</li>
      </ol>
      <label className="sr-only" htmlFor="yt-cookies">YouTube cookies</label>
      <textarea id="yt-cookies" className="yt-cookies focusable" rows={compact ? 3 : 5} placeholder="Paste the cookies.txt (or Cookie-Editor JSON) here" value={text} onChange={(e) => setText(e.target.value)} spellCheck={false} autoComplete="off" />
      <input ref={file} type="file" accept=".txt,.json,text/plain,application/json" hidden onChange={(e) => void pick(e)} />
      <div className="set-actions">
        <button type="button" className="btn btn-primary focusable" disabled={!text.trim() || link.isPending} onClick={submit}>{link.isPending ? 'Checking with YouTube…' : 'Sign in'}</button>
        <button type="button" className="btn focusable" onClick={() => file.current?.click()}>Choose file</button>
        {replacing && <button type="button" className="btn focusable" onClick={() => { setReplacing(false); setText(''); }}>Cancel</button>}
      </div>
      {link.error && <p className="set-note yt-error" role="alert">{link.error.message}</p>}
      <p className="set-note">The cookies stay on your Tachyon server and are only used to talk to YouTube for this profile.</p>
    </div>
  );

  return (
    <div className="yt-signin">
      <p className="set-note">{accountLine(s)}</p>
      {s.error && <p className="set-note yt-error" role="alert">{s.error}</p>}
      {s.account === 'server' && <p className="set-note">{s.markWatched ? "What you watch here is added to that account's YouTube history." : "What you watch here stays in Tachyon; YouTube's history isn't changed."}</p>}
      {s.signedIn && !replacing && (
        <>
          <label className="set-field set-check" htmlFor="yt-mark">
            <input id="yt-mark" type="checkbox" className="focusable" checked={s.markWatched ?? true} onChange={(e) => prefs.mutate({ markWatched: e.target.checked })} />
            <span>Add what I watch here to my YouTube history</span>
          </label>
          <div className="set-actions">
            <button type="button" className="btn focusable" onClick={() => setReplacing(true)}>Replace cookies</button>
            <button type="button" className="btn focusable" disabled={unlink.isPending} onClick={() => unlink.mutate()}>Sign out of YouTube</button>
          </div>
        </>
      )}
      {(!s.signedIn || replacing) && form}
    </div>
  );
}
