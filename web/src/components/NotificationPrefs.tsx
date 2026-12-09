import { useEffect, useState } from 'react';
import { ApiError } from '../api/client';
import { usePrefs, useSavePrefs } from '../api/notifications';

/** Settings: which notifications you get, in the app and by email. */
export function NotificationPrefs() {
  const prefs = usePrefs();
  const save = useSavePrefs();
  const [email, setEmail] = useState('');
  useEffect(() => setEmail(prefs.data?.email ?? ''), [prefs.data?.email]);
  const p = prefs.data;
  if (!p) return null;
  const error = save.error instanceof ApiError ? save.error.message : null;
  return (
    <section className="set-section" aria-labelledby="set-notify">
      <h2 id="set-notify">Notifications</h2>
      <label className="set-row">
        <input type="checkbox" checked={p.channels.inApp} onChange={(e) => save.mutate({ channels: { inApp: e.target.checked } })} />
        <span>Show notifications in the app (the bell)</span>
      </label>
      {p.emailAvailable && (
        <>
          <label className="set-row">
            <input type="checkbox" checked={p.channels.email} onChange={(e) => save.mutate({ channels: { email: e.target.checked } })} />
            <span>Send me email</span>
          </label>
          <form className="set-row" onSubmit={(e) => { e.preventDefault(); save.mutate({ email: email.trim() }); }}>
            <label htmlFor="notify-email">Email address</label>
            <input id="notify-email" className="input" type="email" value={email} onChange={(e) => setEmail(e.target.value)} placeholder="you@example.com" autoComplete="email" />
            <button type="submit" className="btn btn-sm focusable" disabled={save.isPending || email.trim() === p.email}>Save</button>
          </form>
        </>
      )}
      <fieldset className="set-kinds">
        <legend>Tell me when</legend>
        {p.kinds.map((k) => (
          <label key={k.kind} className="set-row">
            <input type="checkbox" checked={k.enabled} onChange={(e) => save.mutate({ types: { [k.kind]: e.target.checked } })} />
            <span>{k.label}</span>
          </label>
        ))}
      </fieldset>
      {error && <p className="req-error" role="alert">{error}</p>}
    </section>
  );
}
