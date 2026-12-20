import { useState, type FormEvent } from 'react';
import { useNavigate, useSearchParams } from 'react-router-dom';
import { redeemEmailLink } from '../api/email';
import { approvePairing } from '../api/pairing';
import { ApiError } from '../api/client';
import { Logo } from '../components/Icons';
import { useAuth } from '../lib/auth';
import { usePageTitle } from '../lib/usePageTitle';

/** /email-sign-in?token=...: the link in the sign-in mail. A button, not automatic, so mail scanners that open links don't use it up. */
export default function EmailSignIn() {
  const [params] = useSearchParams();
  const token = params.get('token') ?? '';
  /** A TV that asked for this link: signing in here signs it in too. */
  const pair = params.get('pair');
  const { adoptLogin } = useAuth();
  const navigate = useNavigate();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [needsCode, setNeedsCode] = useState(false);
  const [code, setCode] = useState('');
  usePageTitle('Sign in');

  const go = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      const res = await redeemEmailLink(token, needsCode ? code.trim() : undefined);
      adoptLogin(res);
      if (pair) await approvePairing(pair).catch(() => undefined);
      navigate(res.profiles.length > 1 ? '/profiles' : '/', { replace: true });
    } catch (err) {
      if (err instanceof ApiError && err.code === 'two_factor_required') {
        if (needsCode && code) setError('That code is not right. Codes change every 30 seconds; try the current one.');
        setNeedsCode(true);
      } else {
        setError(err instanceof ApiError ? err.message : 'Could not sign in. Ask for a new link.');
      }
    } finally {
      setBusy(false);
    }
  };

  return (
    <main className="auth" id="main">
      <div className="auth-card">
        <div className="auth-brand"><Logo size={34} /><span>Tachyon</span></div>
        <h1>Sign in</h1>
        <p className="auth-sub">to {window.location.host}</p>
        <form onSubmit={go} className="auth-form">
          {needsCode && (
            <label>
              <span>Code from your authenticator app</span>
              <input className="field" value={code} onChange={(e) => setCode(e.target.value)} autoComplete="one-time-code" autoCapitalize="none" spellCheck={false} placeholder="123456" required autoFocus />
            </label>
          )}
          {error && <p className="auth-error" role="alert">{error}</p>}
          <button type="submit" className="btn btn-primary focusable" disabled={busy || !token}>{busy ? 'Signing in…' : pair ? 'Sign in here and on the TV' : 'Sign in'}</button>
          {!pair && token && <a className="btn focusable" href={`tachyon://signin?s=${encodeURIComponent(window.location.origin)}&t=${encodeURIComponent(token)}`}>Open the Tachyon app instead</a>}
        </form>
      </div>
    </main>
  );
}
