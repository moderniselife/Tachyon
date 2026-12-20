import { useEffect, useState } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { confirmEmail } from '../api/email';
import { ApiError } from '../api/client';
import { Logo } from '../components/Icons';
import { usePageTitle } from '../lib/usePageTitle';

/** /confirm-email?token=...: the link in the mail that asks to confirm an address. */
export default function ConfirmEmail() {
  const [params] = useSearchParams();
  const token = params.get('token') ?? '';
  const [state, setState] = useState<'working' | 'done' | string>('working');
  usePageTitle('Confirm your email');

  useEffect(() => {
    let off = false;
    if (!token) { setState('This link is missing its code. Open the link in the email again.'); return; }
    confirmEmail(token).then(
      () => !off && setState('done'),
      (e) => !off && setState(e instanceof ApiError ? e.message : 'Could not confirm. Try the link again.'),
    );
    return () => { off = true; };
  }, [token]);

  return (
    <main className="auth" id="main">
      <div className="auth-card">
        <div className="auth-brand"><Logo size={34} /><span>Tachyon</span></div>
        <h1>{state === 'done' ? 'Email confirmed' : 'Confirm your email'}</h1>
        {state === 'working' && <p className="auth-sub">One moment…</p>}
        {state === 'done' && <p className="auth-sub">You can now sign in with a link sent to this address.</p>}
        {state !== 'working' && state !== 'done' && <p className="auth-error" role="alert">{state}</p>}
        <p className="auth-sub"><Link to="/">Back to Tachyon</Link></p>
      </div>
    </main>
  );
}
