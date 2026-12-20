import { useEffect, useState, type FormEvent } from 'react';
import { PosterWall } from '../components/PosterWall';
import { Link, Navigate, useNavigate, useParams } from 'react-router-dom';
import { api, ApiError, PROFILE_KEY, TOKEN_KEY } from '../api/client';
import { Logo } from '../components/Icons';
import { useQueryClient } from '@tanstack/react-query';
import type { LoginResponse } from '../api/types';
import { useAuth } from '../lib/auth';
import { writeJson, writeStore } from '../lib/storage';
import { usePageTitle } from '../lib/usePageTitle';
import { validatePassword, validateUsername } from './validate';

/** Public sign-up with an invite code: /invite/:code */
export default function Invite() {
  const { code = '' } = useParams();
  const { token } = useAuth();
  const qc = useQueryClient();
  const navigate = useNavigate();
  const [state, setState] = useState<'checking' | 'valid' | 'invalid'>('checking');
  const [serverName, setServerName] = useState('Tachyon');
  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  const [confirm, setConfirm] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [shown, setShown] = useState(false);
  usePageTitle('Join');

  useEffect(() => {
    let off = false;
    api.get<{ valid: boolean; serverName?: string }>(`/auth/invite/${encodeURIComponent(code)}`).then(
      (r) => {
        if (off) return;
        setState('valid');
        if (r.serverName) setServerName(r.serverName);
      },
      () => !off && setState('invalid'),
    );
    return () => { off = true; };
  }, [code]);

  if (token && state !== 'valid') return <Navigate to="/" replace />;

  const userErr = validateUsername(username);
  const passErr = validatePassword(password);
  const matchErr = password !== confirm ? 'The passwords do not match.' : null;

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setShown(true);
    setError(null);
    if (userErr || passErr || matchErr) return;
    setBusy(true);
    try {
      const res = await api.post<LoginResponse>(`/auth/invite/${encodeURIComponent(code)}`, { username: username.trim(), password });
      // Same as signing in: the app reads these on load.
      writeStore(TOKEN_KEY, res.token);
      writeStore(PROFILE_KEY, null);
      writeJson('tachyon.user', res.user);
      writeJson('tachyon.profiles', res.profiles);
      qc.clear();
      window.location.assign('/');
      void navigate;
    } catch (err) {
      setError(err instanceof ApiError ? err.message : 'Could not create the account.');
      setBusy(false);
    }
  };

  return (
    <main className="auth" id="main">
      <PosterWall />
      <div className="auth-card">
        <div className="auth-brand"><Logo size={40} /><span>Tachyon</span></div>
        {state === 'checking' && <p className="auth-sub" role="status">Checking your invite…</p>}
        {state === 'invalid' && (
          <>
            <h1>Invite not valid</h1>
            <p className="auth-sub">This invite has expired, been used up or been revoked. Ask whoever sent it for a new one.</p>
            <Link to="/login" className="btn focusable">Go to sign in</Link>
          </>
        )}
        {state === 'valid' && (
          <>
            <h1>Join {serverName}</h1>
            <p className="auth-sub">Choose a username and password to create your account.</p>
            <p className="auth-hint">Server: {window.location.host}</p>
            <form onSubmit={submit} className="auth-form" noValidate>
              <label>
                <span>Username</span>
                <input className="field" value={username} onChange={(e) => setUsername(e.target.value)} autoComplete="username" autoCapitalize="none" autoFocus maxLength={64} />
                {shown && userErr && <span className="auth-error" role="alert">{userErr}</span>}
              </label>
              <label>
                <span>Password</span>
                <input className="field" type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoComplete="new-password" />
                {shown && passErr && <span className="auth-error" role="alert">{passErr}</span>}
              </label>
              <label>
                <span>Confirm password</span>
                <input className="field" type="password" value={confirm} onChange={(e) => setConfirm(e.target.value)} autoComplete="new-password" />
                {shown && matchErr && <span className="auth-error" role="alert">{matchErr}</span>}
              </label>
              {error && <p className="auth-error" role="alert">{error}</p>}
              <button type="submit" className="btn btn-primary focusable" disabled={busy}>{busy ? 'Creating account…' : 'Create account'}</button>
            </form>
          </>
        )}
      </div>
    </main>
  );
}
