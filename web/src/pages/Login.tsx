import { useEffect, useState, type FormEvent } from 'react';
import { Navigate, useNavigate } from 'react-router-dom';
import { api, ApiError } from '../api/client';
import { Logo } from '../components/Icons';
import { EmailLink } from '../components/EmailLink';
import { PairTv } from '../components/PairTv';
import { hostInfo } from '../lib/hostBridge';
import { PosterWall } from '../components/PosterWall';
import { useAuth } from '../lib/auth';
import { usePageTitle } from '../lib/usePageTitle';

const MOCK = import.meta.env.VITE_MOCK === '1';

export default function Login() {
  const { token, login, setup } = useAuth();
  const [needsSetup, setNeedsSetup] = useState(false);
  const [confirm, setConfirm] = useState('');
  const navigate = useNavigate();
  const [username, setUsername] = useState(MOCK ? 'demo' : '');
  const [password, setPassword] = useState(MOCK ? 'demo' : '');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // Two-factor accounts: after the password, the code from the authenticator (or a recovery code).
  const [needsCode, setNeedsCode] = useState(false);
  const [code, setCode] = useState('');
  const [tvCode, setTvCode] = useState<string | null>(null);
  usePageTitle(needsSetup ? 'Set up' : 'Sign in');

  // First run: the server has no admin yet.
  useEffect(() => {
    let off = false;
    api.get<{ needed: boolean }>('/auth/setup').then((r) => !off && setNeedsSetup(!!r.needed), () => undefined);
    return () => { off = true; };
  }, []);

  if (token) return <Navigate to="/" replace />;
  // First run: the guided setup creates the admin account.
  if (needsSetup) return <Navigate to="/setup" replace />;

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setError(null);
    if (needsSetup && password.length < 10) return setError('Choose a password of at least 10 characters.');
    if (needsSetup && password !== confirm) return setError('The passwords do not match.');
    setBusy(true);
    try {
      const res = needsSetup ? await setup(username.trim(), password) : await login(username.trim(), password, needsCode ? code.trim() : undefined);
      navigate(res.profiles.length > 1 ? '/profiles' : '/', { replace: true });
    } catch (err) {
      if (err instanceof ApiError && err.code === 'two_factor_required') {
        if (needsCode && code) setError('That code is not right. Codes change every 30 seconds; try the current one.');
        setNeedsCode(true);
        setCode('');
      } else if (err instanceof ApiError && err.status === 429) {
        setError('Too many attempts. Wait a few minutes and try again.');
      } else {
        setError(err instanceof ApiError && err.status === 401 ? 'That username or password is not right.' : err instanceof Error ? err.message : 'Could not sign in.');
      }
    } finally {
      setBusy(false);
    }
  };

  return (
    <main className="auth" id="main">
      <PosterWall />
      <div className="auth-card">
        <div className="auth-brand"><Logo size={34} /><span>Tachyon</span></div>
        <h1>{needsSetup ? 'Create your account' : 'Sign in'}</h1>
        <p className="auth-sub">{needsSetup ? 'This server is new. Create the admin account to get started.' : `to ${window.location.host}`}</p>
        <form onSubmit={submit} className="auth-form">
          <label>
            <span>Username</span>
            <input className="field" value={username} onChange={(e) => { setUsername(e.target.value); setNeedsCode(false); }} autoComplete="username" autoCapitalize="none" required autoFocus />
          </label>
          <label>
            <span>Password</span>
            <input className="field" type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoComplete={needsSetup ? 'new-password' : 'current-password'} minLength={needsSetup ? 10 : undefined} required />
          </label>
          {needsCode && (
            <label>
              <span>Code from your authenticator app</span>
              <input className="field" value={code} onChange={(e) => setCode(e.target.value)} autoComplete="one-time-code" inputMode="text" autoCapitalize="none" spellCheck={false} placeholder="123456" required autoFocus />
              <small className="auth-hint">Lost your phone? Enter one of your recovery codes instead.</small>
            </label>
          )}
          {needsSetup && (
            <label>
              <span>Confirm password</span>
              <input className="field" type="password" value={confirm} onChange={(e) => setConfirm(e.target.value)} autoComplete="new-password" required />
            </label>
          )}
          {error && <p className="auth-error" role="alert">{error}</p>}
          <button type="submit" className="btn btn-primary focusable" disabled={busy}>{busy ? 'Signing in…' : 'Sign in'}</button>
        </form>
        {!needsSetup && !MOCK && <EmailLink pairCode={hostInfo()?.platform === 'xbox' ? tvCode : null} />}
        {!needsSetup && !MOCK && <PairTv onCode={setTvCode} onDone={(n) => navigate(n > 1 ? '/profiles' : '/', { replace: true })} />}
        {!needsSetup && <p className="auth-help">Forgot your password? The person who runs this server can reset it from Settings.</p>}
        {MOCK && <p className="auth-note">Mock API enabled: any username and password works.</p>}
      </div>
    </main>
  );
}
