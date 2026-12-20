import { useCallback, useEffect, useState } from 'react';
import { pollPairing, startPairing, type PairStart } from '../api/pairing';
import { useAuth } from '../lib/auth';
import { pairLink } from '../lib/pairLink';
import { QrCode } from './QrCode';

/** "Sign in with your phone" on the sign-in screen: a QR code and a short code. A phone that is already
 *  signed in scans it (or types the code) and says yes; this device then gets a session of its own. */
export function PairTv({ onDone, onCode }: { onDone: (profiles: number) => void; onCode?: (code: string | null) => void }) {
  const { adoptLogin } = useAuth();
  const [open, setOpen] = useState(false);
  const [pair, setPair] = useState<PairStart | null>(null);
  const [failed, setFailed] = useState(false);

  useEffect(() => { onCode?.(open && pair ? pair.code : null); }, [open, pair, onCode]);

  const begin = useCallback(() => {
    setFailed(false);
    setPair(null);
    startPairing().then(setPair, () => setFailed(true));
  }, []);

  useEffect(() => {
    if (open) begin();
  }, [open, begin]);

  // Ask every two seconds; a code lasts ten minutes, then a new one is made.
  useEffect(() => {
    if (!open || !pair) return;
    let live = true;
    const ends = Date.now() + pair.expiresIn * 1000 - 5000;
    const t = setInterval(() => {
      if (Date.now() > ends) return begin();
      pollPairing(pair.code, pair.secret).then(
        (r) => {
          if (live && r.status === 'approved') {
            live = false;
            adoptLogin(r.login);
            onDone(r.login.profiles.length);
          }
        },
        () => live && begin(),
      );
    }, 2000);
    return () => { live = false; clearInterval(t); };
  }, [open, pair, begin, adoptLogin, onDone]);

  if (!open) {
    return <button type="button" className="btn focusable auth-alt" onClick={() => setOpen(true)}>Sign in with your phone</button>;
  }
  return (
    <div className="pair-tv" role="group" aria-label="Sign in with your phone">
      {failed ? (
        <p className="auth-error" role="alert">Could not get a code from the server. <button type="button" className="btn focusable" onClick={begin}>Try again</button></p>
      ) : !pair ? (
        <p className="auth-sub">Getting a code…</p>
      ) : (
        <>
          <QrCode text={pairLink(window.location.origin, pair.code)} label="Scan with Tachyon on your phone to sign in here" className="pair-qr" />
          <p className="set-code" aria-label={`Code ${pair.code.split('').join(' ')}`}>{pair.code}</p>
          <p className="auth-sub">On your phone, open Tachyon, then Settings, Sign in a TV. Scan this code or type it there.</p>
        </>
      )}
      <button type="button" className="btn focusable" onClick={() => setOpen(false)}>Cancel</button>
    </div>
  );
}
