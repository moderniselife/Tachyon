import { useMemo, useState, type FormEvent } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api, ApiError } from '../api/client';
import { qrMatrix, qrPath } from '../lib/qr';

export interface SessionInfo {
  id: string;
  createdAt: string;
  lastSeenAt: string;
  expiresAt: string;
  client: string;
  ip: string | null;
  kind: string;
  current: boolean;
}

const errText = (e: unknown, fallback: string) => (e instanceof ApiError || e instanceof Error ? e.message : fallback);

/** "3 minutes ago", "2 days ago". */
export function since(iso: string, now = Date.now()): string {
  const s = Math.max(0, Math.round((now - new Date(iso).getTime()) / 1000));
  if (s < 90) return 'just now';
  const units: [number, string][] = [[86400 * 30, 'month'], [86400, 'day'], [3600, 'hour'], [60, 'minute']];
  for (const [n, u] of units) {
    const v = Math.floor(s / n);
    if (v >= 1) return `${v} ${u}${v === 1 ? '' : 's'} ago`;
  }
  return 'just now';
}

export function sessionLabel(s: Pick<SessionInfo, 'client' | 'kind'>): string {
  const c = s.client?.trim();
  if (c) return c;
  return s.kind === 'jellyfin' ? 'A Jellyfin app' : 'A browser or app';
}

function Sessions() {
  const qc = useQueryClient();
  const q = useQuery({ queryKey: ['account', 'sessions'], queryFn: () => api.get<{ items: SessionInfo[] }>('/account/sessions') });
  const one = useMutation({ mutationFn: (id: string) => api.del(`/account/sessions/${encodeURIComponent(id)}`), onSuccess: () => qc.invalidateQueries({ queryKey: ['account', 'sessions'] }) });
  const others = useMutation({ mutationFn: () => api.del<{ signedOut: number }>('/account/sessions/others'), onSuccess: () => qc.invalidateQueries({ queryKey: ['account', 'sessions'] }) });
  const items = q.data?.items ?? [];
  return (
    <div className="acct-block">
      <h3>Where you're signed in</h3>
      {q.isLoading && <p className="set-note">Loading…</p>}
      {q.isError && <p className="set-note" role="alert">Could not load your sessions.</p>}
      <ul className="acct-sessions">
        {items.map((s) => (
          <li key={s.id}>
            <div>
              <strong>{sessionLabel(s)}</strong>{s.current && <span className="acct-here">This device</span>}
              <span className="set-note">{s.ip ? `${s.ip}, ` : ''}active {since(s.lastSeenAt)}, signed in {since(s.createdAt)}</span>
            </div>
            {!s.current && (
              <button type="button" className="btn focusable" disabled={one.isPending} onClick={() => one.mutate(s.id)}>Sign out</button>
            )}
          </li>
        ))}
      </ul>
      {items.filter((s) => !s.current).length > 0 && (
        <div className="set-actions">
          <button type="button" className="btn focusable" disabled={others.isPending} onClick={() => others.mutate()}>Sign out everywhere else</button>
        </div>
      )}
      {others.isSuccess && <p className="set-note" role="status">Signed out of {others.data.signedOut} other {others.data.signedOut === 1 ? 'session' : 'sessions'}.</p>}
    </div>
  );
}

function ChangePassword() {
  const [current, setCurrent] = useState('');
  const [next, setNext] = useState('');
  const [confirm, setConfirm] = useState('');
  const [msg, setMsg] = useState<{ ok: boolean; text: string } | null>(null);
  const qc = useQueryClient();
  const change = useMutation({
    mutationFn: () => api.post<{ signedOut: number }>('/account/password', { current, new: next }),
    onSuccess: (r) => {
      setCurrent(''); setNext(''); setConfirm('');
      setMsg({ ok: true, text: r.signedOut ? `Password changed. ${r.signedOut} other ${r.signedOut === 1 ? 'session was' : 'sessions were'} signed out.` : 'Password changed.' });
      qc.invalidateQueries({ queryKey: ['account', 'sessions'] });
    },
    onError: (e) => setMsg({ ok: false, text: errText(e, 'Could not change the password.') }),
  });
  const submit = (e: FormEvent) => {
    e.preventDefault();
    setMsg(null);
    if (next !== confirm) return setMsg({ ok: false, text: 'The new passwords do not match.' });
    if (next.length < 10) return setMsg({ ok: false, text: 'Use at least 10 characters.' });
    change.mutate();
  };
  return (
    <form className="acct-block acct-form" onSubmit={submit}>
      <h3>Password</h3>
      <label className="set-field"><span>Current password</span><input className="field" type="password" autoComplete="current-password" value={current} onChange={(e) => setCurrent(e.target.value)} required /></label>
      <label className="set-field"><span>New password</span><input className="field" type="password" autoComplete="new-password" minLength={10} value={next} onChange={(e) => setNext(e.target.value)} required /></label>
      <label className="set-field"><span>New password again</span><input className="field" type="password" autoComplete="new-password" value={confirm} onChange={(e) => setConfirm(e.target.value)} required /></label>
      <p className="set-note">At least 10 characters. Changing it signs out every other device.</p>
      <div className="set-actions"><button type="submit" className="btn btn-primary focusable" disabled={change.isPending}>Change password</button></div>
      {msg && <p className={msg.ok ? 'set-note' : 'auth-error'} role={msg.ok ? 'status' : 'alert'}>{msg.text}</p>}
    </form>
  );
}

function Qr({ text }: { text: string }) {
  const qr = useMemo(() => {
    const m = qrMatrix(text);
    return m ? qrPath(m) : null;
  }, [text]);
  if (!qr) return null;
  return (
    <svg className="acct-qr" viewBox={`0 0 ${qr.size} ${qr.size}`} role="img" aria-label="QR code for your authenticator app" shapeRendering="crispEdges">
      <rect width={qr.size} height={qr.size} fill="#fff" />
      <path d={qr.path} fill="#000" />
    </svg>
  );
}

function TwoFactor() {
  const qc = useQueryClient();
  const state = useQuery({ queryKey: ['account', 'two-factor'], queryFn: () => api.get<{ enabled: boolean; recoveryCodesLeft: number }>('/account/two-factor') });
  const [step, setStep] = useState<'idle' | 'password' | 'scan' | 'codes' | 'off'>('idle');
  const [password, setPassword] = useState('');
  const [code, setCode] = useState('');
  const [setup, setSetup] = useState<{ secret: string; otpauthUrl: string } | null>(null);
  const [codes, setCodes] = useState<string[]>([]);
  const [error, setError] = useState<string | null>(null);
  const reset = () => { setPassword(''); setCode(''); setError(null); };

  const start = useMutation({
    mutationFn: () => api.post<{ secret: string; otpauthUrl: string }>('/account/two-factor/setup', { password }),
    onSuccess: (r) => { setSetup(r); reset(); setStep('scan'); },
    onError: (e) => setError(errText(e, 'Could not start the setup.')),
  });
  const enable = useMutation({
    mutationFn: () => api.post<{ recoveryCodes: string[] }>('/account/two-factor/enable', { code: code.trim() }),
    onSuccess: (r) => { setCodes(r.recoveryCodes); setSetup(null); reset(); setStep('codes'); qc.invalidateQueries({ queryKey: ['account', 'two-factor'] }); },
    onError: (e) => setError(errText(e, 'That code did not work.')),
  });
  const disable = useMutation({
    mutationFn: () => api.del('/account/two-factor', { password, code: code.trim() }),
    onSuccess: () => { reset(); setStep('idle'); qc.invalidateQueries({ queryKey: ['account', 'two-factor'] }); },
    onError: (e) => setError(errText(e, 'Could not turn it off.')),
  });

  const on = state.data?.enabled ?? false;
  return (
    <div className="acct-block">
      <h3>Two-step sign-in</h3>
      <p className="set-note">
        {on
          ? `On. Signing in needs your password and a code from your authenticator app. ${state.data?.recoveryCodesLeft ?? 0} recovery codes left.`
          : 'Off. Turn it on to need a code from an authenticator app (1Password, Google Authenticator, Authy, iCloud Passwords) as well as your password.'}
      </p>
      {on && (
        <p className="set-note">Jellyfin apps can't ask for a code: sign in to them by typing the 6-digit code straight after your password.</p>
      )}

      {step === 'idle' && (
        <div className="set-actions">
          {on
            ? <button type="button" className="btn focusable" onClick={() => setStep('off')}>Turn off</button>
            : <button type="button" className="btn btn-primary focusable" onClick={() => setStep('password')}>Turn on</button>}
        </div>
      )}

      {step === 'password' && (
        <form className="acct-form" onSubmit={(e) => { e.preventDefault(); setError(null); start.mutate(); }}>
          <label className="set-field"><span>Your password</span><input className="field" type="password" autoComplete="current-password" value={password} onChange={(e) => setPassword(e.target.value)} required autoFocus /></label>
          <div className="set-actions">
            <button type="submit" className="btn btn-primary focusable" disabled={start.isPending}>Continue</button>
            <button type="button" className="btn focusable" onClick={() => { reset(); setStep('idle'); }}>Cancel</button>
          </div>
        </form>
      )}

      {step === 'scan' && setup && (
        <form className="acct-form" onSubmit={(e) => { e.preventDefault(); setError(null); enable.mutate(); }}>
          <p className="set-note">Scan this with your authenticator app, or on this phone <a className="ad-link" href={setup.otpauthUrl}>open it in the app</a>.</p>
          <Qr text={setup.otpauthUrl} />
          <p className="set-note">Can't scan? Enter this key: <code className="acct-key">{setup.secret.replace(/(.{4})/g, '$1 ').trim()}</code></p>
          <label className="set-field"><span>Code the app shows</span><input className="field" value={code} onChange={(e) => setCode(e.target.value)} inputMode="numeric" autoComplete="one-time-code" pattern="[0-9 ]{6,7}" placeholder="123456" required autoFocus /></label>
          <div className="set-actions">
            <button type="submit" className="btn btn-primary focusable" disabled={enable.isPending}>Turn on</button>
            <button type="button" className="btn focusable" onClick={() => { reset(); setSetup(null); setStep('idle'); }}>Cancel</button>
          </div>
        </form>
      )}

      {step === 'codes' && (
        <div className="acct-form">
          <p className="set-note"><strong>Two-step sign-in is on.</strong> Keep these recovery codes somewhere safe, such as your password manager. Each one signs you in once if you lose your phone. They won't be shown again.</p>
          <ul className="acct-codes">{codes.map((c) => <li key={c}><code>{c}</code></li>)}</ul>
          <div className="set-actions">
            <button type="button" className="btn focusable" onClick={() => navigator.clipboard?.writeText(codes.join('\n')).catch(() => undefined)}>Copy codes</button>
            <button type="button" className="btn btn-primary focusable" onClick={() => { setCodes([]); setStep('idle'); }}>I've saved them</button>
          </div>
        </div>
      )}

      {step === 'off' && (
        <form className="acct-form" onSubmit={(e) => { e.preventDefault(); setError(null); disable.mutate(); }}>
          <label className="set-field"><span>Your password</span><input className="field" type="password" autoComplete="current-password" value={password} onChange={(e) => setPassword(e.target.value)} required autoFocus /></label>
          <label className="set-field"><span>Code from your app, or a recovery code</span><input className="field" value={code} onChange={(e) => setCode(e.target.value)} autoComplete="one-time-code" required /></label>
          <div className="set-actions">
            <button type="submit" className="btn focusable" disabled={disable.isPending}>Turn off two-step sign-in</button>
            <button type="button" className="btn focusable" onClick={() => { reset(); setStep('idle'); }}>Cancel</button>
          </div>
        </form>
      )}
      {error && <p className="auth-error" role="alert">{error}</p>}
    </div>
  );
}

/** Settings > Account: signed-in devices, password, two-step sign-in. */
export function AccountSecurity() {
  return (
    <>
      <Sessions />
      <ChangePassword />
      <TwoFactor />
    </>
  );
}
