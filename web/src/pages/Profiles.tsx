import { useState, type FormEvent } from 'react';
import { PosterWall } from '../components/PosterWall';
import { useLocation, useNavigate } from 'react-router-dom';
import { Logo } from '../components/Icons';
import { RenameProfile } from '../components/RenameProfile';
import { markProfilePicked, useAuth } from '../lib/auth';
import { useSpatialNav } from '../lib/useSpatialNav';
import { useSettings } from '../lib/settings';
import { usePageTitle } from '../lib/usePageTitle';
import { profileError } from '../lib/profileError';
import { AUDIENCES } from '../lib/audience';
import { profileMark } from '../lib/profileLook';

export default function Profiles() {
  const { profiles, profile, selectProfile, addProfile, setDefaultProfile, user } = useAuth();
  const location = useLocation();
  const next = (location.state as { next?: string } | null)?.next ?? '/';
  const [adding, setAdding] = useState(false);
  const [newName, setNewName] = useState('');
  const [audience, setAudience] = useState<string | null>(null);
  const done = () => {
    markProfilePicked();
    navigate(next, { replace: true });
  };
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
      // the profile this browser is already on needs no switch (nor its PIN again)
      if (id !== profile?.id) await selectProfile(id, withPin);
      done();
    } catch (e) {
      setError(profileError(e));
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

  const submitAdd = async (e: FormEvent) => {
    e.preventDefault();
    if (!newName.trim()) return;
    setBusy(true);
    setError(null);
    try {
      await addProfile(newName, audience);
      done();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Couldn't add the profile.");
    } finally {
      setBusy(false);
    }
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
        <h1>{locked ? `Enter ${locked.name}'s PIN` : adding ? 'New profile' : "Who's watching?"}</h1>
        {adding ? (
          <form className="pin-form" onSubmit={(e) => void submitAdd(e)}>
            <p className="auth-sub">Each profile has its own Continue watching, watchlist and recommendations.</p>
            <label htmlFor="new-profile" className="visually-hidden">Profile name</label>
            <input id="new-profile" className="input focusable" placeholder="Name" maxLength={40} value={newName} autoFocus onChange={(e) => setNewName(e.target.value)} />
            <fieldset className="audience">
              <legend>Who's it for?</legend>
              {AUDIENCES.map((a) => (
                <label key={a.label} className={`audience-opt ${audience === a.rating ? 'is-on' : ''}`}>
                  <input type="radio" name="audience" className="focusable" checked={audience === a.rating} onChange={() => setAudience(a.rating)} />
                  <span className="audience-label">{a.label}</span>
                  <span className="audience-hint">{a.hint}</span>
                </label>
              ))}
            </fieldset>
            {audience && <p className="auth-sub">Anything rated above {audience} is hidden on this profile, on every device. Change it later in Settings.</p>}
            {error && <p className="auth-error" role="alert">{error}</p>}
            <div className="pin-actions">
              <button type="button" className="btn focusable" onClick={() => { setAdding(false); setError(null); }}>Back</button>
              <button type="submit" className="btn btn-primary focusable" disabled={busy || !newName.trim()}>Add profile</button>
            </div>
          </form>
        ) : locked ? (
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
                    <span className="profile-av" style={{ background: p.color ?? 'var(--surface-2)' }}>{profileMark(p)}</span>
                    <span className="profile-name">
                      {p.name}
                      {p.hasPin && (
                        <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" aria-hidden="true" style={{ marginLeft: 6 }}>
                          <rect x="5" y="11" width="14" height="10" rx="2" />
                          <path d="M8 11V7a4 4 0 0 1 8 0v4" />
                        </svg>
                      )}
                    </span>
                    {p.isDefault && <span className="profile-default">Opens first</span>}
                  </button>
                </li>
              ))}
              <li>
                <button type="button" className="profile focusable" disabled={busy} onClick={() => { setNewName(''); setAudience(null); setError(null); setAdding(true); }} aria-label="Add a profile">
                  <span className="profile-av profile-add" aria-hidden="true">+</span>
                  <span className="profile-name">Add profile</span>
                </button>
              </li>
            </ul>
            {error && <p className="auth-error" role="alert">{error}</p>}
            {profiles.length === 0 && <p className="auth-sub">{user ? `Signed in as ${user.name}.` : ''} No profiles on this account.</p>}
            {profile && <button type="button" className="btn focusable" onClick={done}>Continue as {profile.name}</button>}
            {profiles.length > 0 && (
              <details className="profile-edit">
                <summary className="focusable">Edit profile</summary>
                <RenameProfile />
              </details>
            )}
            {profiles.length > 1 && !profile?.maxRating && (
              <label className="profile-opens" htmlFor="pp-opens">
                <span>When Tachyon opens</span>
                <select id="pp-opens" className="input focusable" value={profiles.find((p) => p.isDefault)?.id ?? ''} disabled={busy}
                  onChange={(e) => setDefaultProfile(e.target.value || null).catch((err: unknown) => setError(err instanceof Error ? err.message : 'Could not save that.'))}>
                  <option value="">Ask who's watching</option>
                  {profiles.map((p) => <option key={p.id} value={p.id}>Always open as {p.name}</option>)}
                </select>
              </label>
            )}
          </>
        )}
      </div>
    </main>
  );
}
