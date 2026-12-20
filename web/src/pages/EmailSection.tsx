import { useCallback, useEffect, useState, type FormEvent } from 'react';
import { ApiError } from '../api/client';
import { clearMyEmail, getMyEmail, setMyEmail, type MyEmail } from '../api/email';

/** Settings > Email: the address used to sign in with a link. It counts once its link is opened. */
export default function EmailSection() {
  const [mine, setMine] = useState<MyEmail | null>(null);
  const [text, setText] = useState('');
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState<string | null>(null);
  const [editing, setEditing] = useState(false);

  const load = useCallback(() => getMyEmail().then(setMine, () => undefined), []);
  useEffect(() => { void load(); }, [load]);

  const save = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setNote(null);
    try {
      const r = await setMyEmail(text.trim());
      setMine(r);
      setEditing(false);
      setText('');
      setNote(`We sent a link to ${r.pending ?? 'that address'}. Open it to confirm; until then it is not used.`);
    } catch (err) {
      setNote(err instanceof ApiError ? err.message : 'Could not save the email.');
    } finally {
      setBusy(false);
    }
  };

  const remove = async () => {
    setBusy(true);
    setNote(null);
    try {
      await clearMyEmail();
      await load();
    } catch (err) {
      setNote(err instanceof ApiError ? err.message : 'Could not remove the email.');
    } finally {
      setBusy(false);
    }
  };

  if (!mine) return null;
  return (
    <section className="set-section" aria-labelledby="set-email" id="email">
      <h2 id="set-email">Email</h2>
      {mine.email ? (
        <p className="set-note">Signed in with a link sent to <strong>{mine.email}</strong>{mine.signInEnabled ? '.' : ', once the person who runs this server turns that on.'}</p>
      ) : (
        <p className="set-note">Add an email to sign in on a new device without typing a password: we send a link that works once, for 15 minutes.</p>
      )}
      {mine.pending && !mine.confirmed && <p className="set-note" role="status">Waiting for you to open the link sent to {mine.pending}.</p>}
      {editing || !mine.email ? (
        <form className="set-actions" onSubmit={save}>
          <input className="field" type="email" value={text} onChange={(e) => setText(e.target.value)} placeholder="you@example.com" aria-label="Email address" autoComplete="email" required />
          <button type="submit" className="btn btn-primary focusable" disabled={busy || !text.includes('@')}>Send the link</button>
          {mine.email && <button type="button" className="btn focusable" onClick={() => setEditing(false)}>Cancel</button>}
        </form>
      ) : (
        <div className="set-actions">
          <button type="button" className="btn focusable" onClick={() => setEditing(true)}>Change</button>
          <button type="button" className="btn focusable" disabled={busy} onClick={remove}>Remove</button>
        </div>
      )}
      {note && <p className="set-note" role="status">{note}</p>}
    </section>
  );
}
