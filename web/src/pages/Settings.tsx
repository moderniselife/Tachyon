import { Link } from 'react-router-dom';
import { IconBack, IconCheck } from '../components/Icons';
import { useAuth } from '../lib/auth';
import { ACCENTS, useSettings, type TvSetting } from '../lib/settings';
import { usePageTitle } from '../lib/usePageTitle';

const ACCENT_NAMES: Record<string, string> = { '#7C9CFF': 'Periwinkle', '#5EEAD4': 'Mint', '#F0B35A': 'Amber', '#F472B6': 'Rose' };
const TV_OPTIONS: { value: TvSetting; label: string; hint: string }[] = [
  { value: 'auto', label: 'Automatic', hint: 'On large screens without a mouse' },
  { value: 'on', label: 'Always on', hint: '10-foot layout with remote navigation' },
  { value: 'off', label: 'Off', hint: 'Regular desktop or phone layout' },
];

export default function Settings() {
  const { accent, setAccent, tvSetting, setTvSetting, mode } = useSettings();
  const { user, profile, logout } = useAuth();
  usePageTitle('Settings');
  return (
    <div className="settings">
      <Link to="/" className="back-link focusable"><IconBack size={20} />Home</Link>
      <h1 className="settings-h1">Settings</h1>

      <section className="set-section" aria-labelledby="set-accent">
        <h2 id="set-accent">Accent colour</h2>
        <div className="swatches" role="radiogroup" aria-label="Accent colour">
          {ACCENTS.map((c) => (
            <button key={c} type="button" role="radio" aria-checked={accent === c} aria-label={ACCENT_NAMES[c]} className="swatch focusable" style={{ background: c }} onClick={() => setAccent(c)}>
              {accent === c && <IconCheck size={20} />}
            </button>
          ))}
        </div>
      </section>

      <section className="set-section" aria-labelledby="set-tv">
        <h2 id="set-tv">TV mode</h2>
        <div className="options" role="radiogroup" aria-label="TV mode">
          {TV_OPTIONS.map((o) => (
            <button key={o.value} type="button" role="radio" aria-checked={tvSetting === o.value} className={`option focusable ${tvSetting === o.value ? 'is-on' : ''}`} onClick={() => setTvSetting(o.value)}>
              <strong>{o.label}</strong>
              <span>{o.hint}</span>
            </button>
          ))}
        </div>
        <p className="set-note">Current layout: {mode}.</p>
      </section>

      <section className="set-section" aria-labelledby="set-acct">
        <h2 id="set-acct">Account</h2>
        <p className="set-note">Signed in as {user?.name ?? 'unknown'}{profile ? `, profile ${profile.name}` : ''}.</p>
        <div className="set-actions">
          <Link to="/profiles" className="btn focusable">Switch profile</Link>
          <button type="button" className="btn focusable" onClick={logout}>Sign out</button>
        </div>
      </section>
    </div>
  );
}
