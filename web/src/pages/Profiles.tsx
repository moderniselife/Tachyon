import { Link, useNavigate } from 'react-router-dom';
import { Logo } from '../components/Icons';
import { useAuth } from '../lib/auth';
import { useSpatialNav } from '../lib/useSpatialNav';
import { useSettings } from '../lib/settings';
import { usePageTitle } from '../lib/usePageTitle';

export default function Profiles() {
  const { profiles, profile, selectProfile, user } = useAuth();
  const { mode } = useSettings();
  const navigate = useNavigate();
  useSpatialNav(mode === 'tv');
  usePageTitle("Who's watching?");
  return (
    <main className="auth" id="main">
      <div className="auth-card profiles-card">
        <div className="auth-brand"><Logo size={40} /><span>TACHYON</span></div>
        <h1>Who's watching?</h1>
        <ul className="profiles">
          {profiles.map((p) => (
            <li key={p.id}>
              <button
                type="button"
                className={`profile focusable ${profile?.id === p.id ? 'is-current' : ''}`}
                onClick={() => {
                  selectProfile(p.id);
                  navigate('/', { replace: true });
                }}
              >
                <span className="profile-av" style={{ background: p.color ?? 'var(--surface-2)' }}>{p.name.slice(0, 1).toUpperCase()}</span>
                <span className="profile-name">{p.name}</span>
              </button>
            </li>
          ))}
        </ul>
        {profiles.length === 0 && <p className="auth-sub">{user ? `Signed in as ${user.name}.` : ''} No profiles on this account.</p>}
        <Link to="/" className="btn focusable">Continue</Link>
      </div>
    </main>
  );
}
