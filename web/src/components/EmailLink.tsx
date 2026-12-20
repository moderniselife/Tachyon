import { useEffect, useState, type FormEvent } from 'react';
import { ApiError } from '../api/client';
import { emailSignInOn, requestEmailLink } from '../api/email';

/** "Email me a sign-in link" on the sign-in page, when the server offers it. `pairCode`: on a TV (the Xbox app), the code on
 *  screen, so opening the link on a phone signs this TV in too. */
export function EmailLink({ pairCode }: { pairCode?: string | null }) {
  const [enabled, setEnabled] = useState(false);
  const [open, setOpen] = useState(false);
  const [email, setEmail] = useState('');
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState<string | null>(null);

  useEffect(() => {
    let off = false;
    void emailSignInOn().then((on) => !off && setEnabled(on));
    return () => { off = true; };
  }, []);
  if (!enabled) return null;
  if (!open) return <button type="button" className="btn focusable auth-alt" onClick={() => setOpen(true)}>Email me a sign-in link</button>;

  const send = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setNote(null);
    try {
      await requestEmailLink(email.trim(), pairCode);
      setNote(pairCode ? 'If that email has an account, a link is on its way. Open it on your phone and this TV signs in.' : 'If that email has an account, a link is on its way. Open it on this device.');
    } catch (err) {
      setNote(err instanceof ApiError && err.status === 429 ? 'Too many tries. Wait a few minutes and try again.' : err instanceof ApiError ? err.message : 'Could not reach the server. Try again.');
    } finally {
      setBusy(false);
    }
  };
  return (
    <form className="auth-form" onSubmit={send} aria-label="Email me a sign-in link">
      <p className="auth-sub">We email you a link that works once, for 15 minutes.</p>
      <input className="field" type="email" value={email} onChange={(e) => setEmail(e.target.value)} placeholder="you@example.com" aria-label="Email address" autoComplete="email" required autoFocus />
      {note && <p className="auth-sub" role="status">{note}</p>}
      <button type="submit" className="btn btn-primary focusable" disabled={busy || !email.includes('@')}>{busy ? 'Please wait…' : 'Send the link'}</button>
      <button type="button" className="btn focusable" onClick={() => { setOpen(false); setNote(null); }}>Cancel</button>
    </form>
  );
}
