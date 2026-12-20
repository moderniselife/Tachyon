import { useState } from 'react';
import { ApiError } from '../api/client';
import { approvePairing, pairingInfo } from '../api/pairing';
import { useAuth } from '../lib/auth';
import { normaliseCode, parsePairInput, sameServer } from '../lib/pairLink';
import { canScanQr, QrScanner } from './QrScanner';

/** The phone's side: scan the code on a TV (or type it), say yes, and the TV signs itself in.
 *  `first`: a code that came in a link (/pair?c=...). */
export function PairPhone({ first }: { first?: string }) {
  const { user, profile } = useAuth();
  const [text, setText] = useState(first ?? '');
  const [scanning, setScanning] = useState(false);
  const [asking, setAsking] = useState<{ code: string; device: string } | null>(null);
  const [done, setDone] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const look = async (input: string) => {
    setError(null);
    const target = parsePairInput(input);
    if (!target) return setError('That is not a code from a Tachyon TV. It is six letters and numbers.');
    if (!sameServer(target, window.location.origin)) return setError('That TV is waiting on a different server. Open Tachyon for that server on this phone and try again there.');
    setBusy(true);
    try {
      const i = await pairingInfo(target.code);
      setAsking({ code: target.code, device: i.device });
    } catch (e) {
      setError(e instanceof ApiError && e.status === 429 ? 'Too many wrong codes. Wait a few minutes and try again.' : 'That code is wrong or has run out. Check the TV, which shows a new one every ten minutes.');
    } finally {
      setBusy(false);
    }
  };

  const yes = async () => {
    if (!asking) return;
    setBusy(true);
    setError(null);
    try {
      const r = await approvePairing(asking.code);
      setDone(r.device);
      setAsking(null);
      setText('');
    } catch {
      setError('Could not sign the TV in. The code may have run out; check the TV and try again.');
      setAsking(null);
    } finally {
      setBusy(false);
    }
  };

  if (done) {
    return (
      <>
        <p className="set-note" role="status">{done} is signed in. You can sign it out any time from your devices.</p>
        <div className="set-actions"><button type="button" className="btn focusable" onClick={() => setDone(null)}>Sign in another TV</button></div>
      </>
    );
  }
  if (asking) {
    const who = profile?.name ?? user?.name ?? 'you';
    return (
      <>
        <p className="set-note" role="status">Sign in {asking.device} as {who}?</p>
        <div className="set-actions">
          <button type="button" className="btn btn-primary focusable" disabled={busy} onClick={yes}>Sign in</button>
          <button type="button" className="btn focusable" onClick={() => setAsking(null)}>Cancel</button>
        </div>
        {error && <p className="set-note" role="alert">{error}</p>}
      </>
    );
  }
  return (
    <>
      <p className="set-note">Open Tachyon on the TV and choose Sign in with your phone. Then type the code it shows here{canScanQr() ? ', or scan it' : ''}.</p>
      <form className="set-actions" onSubmit={(e) => { e.preventDefault(); void look(text); }}>
        <input className="field pair-code" value={text} onChange={(e) => setText(normaliseCode(e.target.value).slice(0, 6))} placeholder="AB2C3D" aria-label="Code from the TV" autoCapitalize="characters" autoComplete="off" spellCheck={false} />
        <button type="submit" className="btn btn-primary focusable" disabled={busy || text.length < 6}>Next</button>
        {canScanQr() && <button type="button" className="btn focusable" onClick={() => setScanning(true)}>Scan the code</button>}
      </form>
      {scanning && <QrScanner onClose={() => setScanning(false)} onCode={(t) => { setScanning(false); void look(t); }} />}
      {error && <p className="set-note" role="alert">{error}</p>}
    </>
  );
}
