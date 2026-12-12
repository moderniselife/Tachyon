import { useState, type FormEvent } from 'react';
import { PosterWall } from '../components/PosterWall';
import { Link, useNavigate } from 'react-router-dom';
import { Logo } from '../components/Icons';
import { useAuth } from '../lib/auth';
import { useSpatialNav } from '../lib/useSpatialNav';
import { useSettings } from '../lib/settings';
import { usePageTitle } from '../lib/usePageTitle';
import { ApiError } from '../api/client';

export default function Profiles() {
  const { profiles, profile, selectProfile, user } = useAuth();
  const { mode } = useSettings();
  const navigate = useNavigate();
  const [pinFor, setPinFor] = useState<string | null>(null);
  const [pin, setPin] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  useSpatialNav(mode === 'tv');
  usePageTitle("Who's watching?");

  const choose = async (id: string, withPin?: string) => {
    setBusy(true);
    setError(null);
    try {
      await selectProfile(id, withPin);
      navigate('/', { replace: true });
    } catch (e) {
      setError(e instanceof ApiError && e.status === 403 ? 'That PIN is not right.' : 'Could not switch profile. Try again.');
      setPin('');
    } finally {
      setBusy(false);
    }
  };

  const pick = (id: string, hasPin?: boolean) => {
    if (hasPin && id !== profile?.id) {
      setPinFor(id);
      setPin('');
      setError(null);
      return;
    }
    void choose(id);
  };

  const submitPin = (e: FormEvent) => {
    e.preventDefault();
    if (pinFor) void choose(pinFor, pin);
  };

  const locked = profiles.find((p) => p.id === pinFor);
  return (
    <main className="auth" id="main">
      <PosterWall />
      <div className="auth-card profiles-card">
        <div className="auth-brand"><Logo size={40} /><span>Tachyon</span></div>
        <h1>{locked ? `Enter ${locked.name}'s PIN` : "Who's watching?"}</h1>
        {locked ? (
          <form className="pin-form" onSubmit={submitPin}>
            <label htmlFor="pin" className="visually-hidden">PIN for {locked.name}</label>
            <input
              id="pin"
              className="input focusable pin-input"
              type="password"
              inputMode="numeric"
              autoComplete="off"
              pattern="[0-9]*"
              maxLength={8}
              value={pin}
              autoFocus
              onChange={(e) => setPin(e.target.value.replace(/\D/g, ''))}
            />
            {error && <p className="auth-error" role="alert">{error}</p>}
            <div className="pin-actions">
              <button type="button" className="btn focusable" onClick={() => setPinFor(null)}>Back</button>
              <button type="submit" className="btn btn-primary focusable" disabled={busy || pin.length < 4}>Continue</button>
            </div>
          </form>
        ) : (
          <>
            <ul className="profiles">
              {profiles.map((p) => (
                <li key={p.id}>
                  <button
                    type="button"
                    className={`profile focusable ${profile?.id === p.id ? 'is-current' : ''}`}
                    disabled={busy}
                    onClick={() => pick(p.id, p.hasPin)}
                    aria-label={p.hasPin ? `${p.name} (PIN protected)` : p.name}
                  >
                    <span className="profile-av" style={{ background: p.color ?? 'var(--surface-2)' }}>{p.name.slice(0, 1).toUpperCase()}</span>
                    <span className="profile-name">
                      {p.name}
                      {p.hasPin && (
                        <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" aria-hidden="true" style={{ marginLeft: 6 }}>
                          <rect x="5" y="11" width="14" height="10" rx="2" />
                          <path d="M8 11V7a4 4 0 0 1 8 0v4" />
                        </svg>
                      )}
                    </span>
                  </button>
                </li>
              ))}
            </ul>
            {error && <p className="auth-error" role="alert">{error}</p>}
            {profiles.length === 0 && <p className="auth-sub">{user ? `Signed in as ${user.name}.` : ''} No profiles on this account.</p>}
            <Link to="/" className="btn focusable">Continue</Link>
          </>
        )}
      </div>
    </main>
  );
}
