import { useState } from 'react';
import { Link } from 'react-router-dom';
import { useAiStatus, usePreferences, useSetAutoSubtitles, useSetNoKids, useSetSubtitleLanguage } from '../api/ai';
import { useSubtitlesStatus } from '../api/subtitles';
import { DubSettings } from '../components/DubSettings';
import { IconBack, IconCheck } from '../components/Icons';
import { RenameProfile } from '../components/RenameProfile';
import { ASK_PROFILE_KEY, askProfileOnStart, useAuth } from '../lib/auth';
import { loadStillSettings, saveStillAsk, saveStillLimit, STILL_CHOICES } from '../lib/sleepAndWatch';
import { ACCENTS, useSettings, type TvSetting } from '../lib/settings';
import { writeStore } from '../lib/storage';
import { detectOutputChannels, surroundNote, type SurroundChoice } from '../lib/capabilities';
import { usePageTitle } from '../lib/usePageTitle';
import { AUDIENCES, audienceOf } from '../lib/audience';
import TraktSection from './TraktSection';
import HistoryImportSection from './HistoryImportSection';
import DiscordSection from './DiscordSection';
import EmailSection from './EmailSection';
import PairSection from './PairSection';
import ConnectionSection from './ConnectionSection';
import PlexSection from './PlexSection';
import YouTubeSection from './YouTubeSection';

const ACCENT_NAMES: Record<string, string> = { '#7C9CFF': 'Periwinkle', '#5EEAD4': 'Mint', '#F0B35A': 'Amber', '#F472B6': 'Rose' };
const SURROUND_OPTIONS: { value: SurroundChoice; label: string }[] = [
  { value: 'auto', label: 'Automatic' },
  { value: 'on', label: 'On' },
  { value: 'off', label: 'Off' },
];

const TV_OPTIONS: { value: TvSetting; label: string; hint: string }[] = [
  { value: 'auto', label: 'Automatic', hint: 'On large screens without a mouse' },
  { value: 'on', label: 'Always on', hint: '10-foot layout with remote navigation' },
  { value: 'off', label: 'Off', hint: 'Regular desktop or phone layout' },
];

import { NotificationPrefs } from '../components/NotificationPrefs';
import { AccountSecurity } from '../components/AccountSecurity';
import { HideCategories } from '../components/HideCategories';

const MOCK = import.meta.env.VITE_MOCK === '1';

/** "Who's watching?" when Tachyon opens: on unless switched off (per browser). */
function AskProfileSection() {
  const [on, setOn] = useState(askProfileOnStart);
  const { profiles, profile, setProfileRating, setDefaultProfile } = useAuth();
  const def = profiles.find((p) => p.isDefault);
  const opensIn = def ? def.id : on ? 'ask' : 'last';
  const [msg, setMsg] = useState<string | null>(null);
  // a limited profile can't change limits (the server refuses too)
  const canEdit = !profile?.maxRating;
  return (
    <section className="set-section" aria-labelledby="set-profiles">
      <h2 id="set-profiles">Profiles</h2>
      <label className="set-field" htmlFor="set-opens-in">
        <span>When Tachyon opens</span>
        <select
          id="set-opens-in"
          className="input focusable"
          value={opensIn}
          disabled={!canEdit}
          onChange={(e) => {
            const v = e.target.value;
            setMsg(null);
            if (v === 'ask' || v === 'last') {
              setOn(v === 'ask');
              writeStore(ASK_PROFILE_KEY, v === 'ask' ? null : 'off');
              if (def) setDefaultProfile(null).catch((err: unknown) => setMsg(err instanceof Error ? err.message : 'Could not save that.'));
            } else {
              const p = profiles.find((x) => x.id === v);
              setDefaultProfile(v).then(
                () => setMsg(p?.hasPin ? `${p.name} has a PIN, so Tachyon still asks for it.` : null),
                (err: unknown) => setMsg(err instanceof Error ? err.message : 'Could not save that.'),
              );
            }
          }}
        >
          <option value="ask">Ask who's watching</option>
          <option value="last">Carry on as the last profile</option>
          {profiles.map((p) => <option key={p.id} value={p.id}>Open as {p.name}</option>)}
        </select>
      </label>
      <p className="set-note">"Open as" is for every app on this account; the other two are for this browser. Switch profile from My Stuff any time.</p>
      <h3 className="set-h3">Edit profile</h3>
      <RenameProfile />
      <h3 className="set-h3">Who each profile is for</h3>
      {profiles.map((p) => (
        <label key={p.id} className="set-field" htmlFor={`set-aud-${p.id}`}>
          <span>{p.name}</span>
          <select
            id={`set-aud-${p.id}`}
            className="input focusable"
            value={p.maxRating ?? ''}
            disabled={!canEdit}
            onChange={(e) => {
              const r = e.target.value || null;
              setMsg(null);
              setProfileRating(p.id, r).then(
                () => setMsg(r ? `${p.name}: nothing above ${r}.` : `${p.name}: no limit.`),
                (err: unknown) => setMsg(err instanceof Error ? err.message : 'Could not save that.'),
              );
            }}
          >
            {!AUDIENCES.some((a) => a.rating === (p.maxRating ?? null)) && <option value={p.maxRating ?? ''}>{audienceOf(p.maxRating).label}</option>}
            {AUDIENCES.map((a) => <option key={a.label} value={a.rating ?? ''}>{a.label} ({a.hint})</option>)}
          </select>
        </label>
      ))}
      <p className="set-note" role="status">{msg ?? (canEdit ? 'Titles rated above the limit are hidden on that profile, on every device.' : 'Switch to a profile without a limit to change these.')}</p>
    </section>
  );
}

/** Settings > Playback: "Are you still watching?" after several episodes in a row start by themselves. */
function StillWatchingSection() {
  const [{ ask, limit }, setState] = useState(loadStillSettings);
  return (
    <section className="set-section" aria-labelledby="set-still">
      <h2 id="set-still">Playback</h2>
      <label className="set-field set-check" htmlFor="set-still-btn">
        <input id="set-still-btn" type="checkbox" className="focusable" checked={ask} onChange={(e) => { saveStillAsk(e.target.checked); setState(loadStillSettings()); }} />
        <span>Ask if I'm still watching</span>
      </label>
      <p className="set-note">After several episodes in a row start by themselves with no button pressed, the player waits for an answer instead of playing the next one. There is also a sleep timer in the player's Audio menu.</p>
      {ask && (
        <div className="options" role="radiogroup" aria-label="Ask after this many episodes in a row">
          {STILL_CHOICES.map((n) => (
            <button key={n} type="button" role="radio" aria-checked={limit === n} className={`option focusable ${limit === n ? 'is-on' : ''}`} onClick={() => { saveStillLimit(n); setState(loadStillSettings()); }}>
              <strong>{n} episodes</strong>
            </button>
          ))}
        </div>
      )}
    </section>
  );
}

export default function Settings() {
  const { accent, setAccent, tvSetting, setTvSetting, mode, castEnabled, setCastEnabled, levelVolume, setLevelVolume, keepSurround, setKeepSurround } = useSettings();
  const { user, profile, logout } = useAuth();
  usePageTitle('Settings');
  const ai = useAiStatus();
  const prefs = usePreferences();
  const setLang = useSetSubtitleLanguage();
  const setAuto = useSetAutoSubtitles();
  const setNoKids = useSetNoKids();
  const osubs = useSubtitlesStatus();
  return (
    <div className="settings">
      <Link to="/" className="back-link focusable"><IconBack size={20} />Home</Link>
      <h1 className="settings-h1">Settings</h1>

      <section className="set-section" aria-labelledby="set-taste">
        <h2 id="set-taste">Your taste</h2>
        <p className="set-hint">The genres, shows and movies {profile?.name ?? 'this profile'} loves. Discover on the Search page is built from them, on every device.</p>
        <Link to="/taste?edit" className="btn focusable">Change your picks</Link>
        <label className="set-field set-check" htmlFor="set-no-kids">
          <input id="set-no-kids" type="checkbox" className="focusable" checked={!!prefs.data?.noKids} disabled={prefs.isPending || setNoKids.isPending} onChange={(e) => setNoKids.mutate(e.target.checked)} />
          <span>Grown-ups only</span>
        </label>
        <p className="set-note">For a profile the kids watch on sometimes: their cartoons in its history stop counting, and no children's titles are suggested here. They're still in the library, and a profile of their own gets them.</p>
      </section>

      {!MOCK && <HideCategories profileName={profile?.name} />}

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

      <NotificationPrefs />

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

      <section className="set-section" aria-labelledby="set-level">
        <h2 id="set-level">Sound</h2>
        <label className="set-field set-check" htmlFor="set-level-btn">
          <input id="set-level-btn" type="checkbox" className="focusable" checked={levelVolume} onChange={(e) => setLevelVolume(e.target.checked)} />
          <span>Even out volume between titles</span>
        </label>
        <p className="set-note">Titles mastered much louder than usual are turned down to a common level. The server measures each file in the background, so new titles are levelled once they have been measured.</p>
        <h3 id="set-surround">Keep surround sound</h3>
        <div className="options" role="radiogroup" aria-labelledby="set-surround">
          {SURROUND_OPTIONS.map((o) => (
            <button key={o.value} type="button" role="radio" aria-checked={keepSurround === o.value} className={`option focusable ${keepSurround === o.value ? 'is-on' : ''}`} onClick={() => setKeepSurround(o.value)}>
              <strong>{o.label}</strong>
            </button>
          ))}
        </div>
        <p className="set-note">{surroundNote(keepSurround, detectOutputChannels())} Applies from the next title you play.</p>
      </section>

      <StillWatchingSection />

      <AskProfileSection />

      <section className="set-section" aria-labelledby="set-cast">
        <h2 id="set-cast">Casting</h2>
        <label className="set-field set-check" htmlFor="set-cast-btn">
          <input id="set-cast-btn" type="checkbox" className="focusable" checked={castEnabled} onChange={(e) => setCastEnabled(e.target.checked)} />
          <span>Show cast button</span>
        </label>
        <p className="set-note">Chromecast in Chrome and Edge, AirPlay in Safari. Turning this off also stops the Cast SDK from loading (it is fetched from Google only when this is on).</p>
      </section>

      <section className="set-section" aria-labelledby="set-subs">
        <h2 id="set-subs">Subtitles</h2>
        <label className="set-field" htmlFor="set-sublang">
          <span>Preferred subtitle language for {profile?.name ?? 'this profile'}</span>
          <select id="set-sublang" className="field focusable" value={prefs.data?.subtitleLanguage ?? ''} disabled={prefs.isPending || setLang.isPending} onChange={(e) => setLang.mutate(e.target.value || null)}>
            <option value="">No preference</option>
            {(ai.data?.languages ?? []).map((l) => <option key={l.code} value={l.code}>{l.name}</option>)}
          </select>
        </label>
        <p className="set-note">
          {ai.data?.features.subtitles || ai.data?.features.translation
            ? 'When a film has no subtitles in this language, the player offers AI subtitles and AI translation.'
            : 'Used to pick subtitles. AI subtitles and translation appear here when the server has them set up.'}
        </p>
        <label className="set-field set-check" htmlFor="set-auto-subs">
          <input
            id="set-auto-subs"
            type="checkbox"
            className="focusable"
            checked={!!prefs.data?.autoSubtitles}
            disabled={prefs.isPending || setAuto.isPending || !prefs.data?.subtitleLanguage}
            onChange={(e) => setAuto.mutate(e.target.checked)}
          />
          <span>Always show subtitles</span>
        </label>
        <p className="set-note">
          {!prefs.data?.subtitleLanguage
            ? 'Pick a language above first.'
            : osubs.data?.enabled
              ? 'Subtitles in this language come on for everything. When a file has none, Tachyon downloads them from a subtitle provider as it starts.'
              : 'Subtitles in this language come on for everything that has them. Downloading missing ones needs a subtitle provider set up in Admin.'}
        </p>
        {(setLang.isError || setAuto.isError) && <p className="set-note" role="alert">Could not save that.</p>}
      </section>

      <DubSettings />

      <PlexSection />
      <YouTubeSection />
      <TraktSection />
      <HistoryImportSection />
      {!MOCK && <EmailSection />}
      {!MOCK && <PairSection />}
      {!MOCK && <ConnectionSection />}
      {!MOCK && <DiscordSection />}

      <section className="set-section" aria-labelledby="set-acct">
        <h2 id="set-acct">Account</h2>
        <p className="set-note">Signed in as {user?.name ?? 'unknown'}{profile ? `, profile ${profile.name}` : ''}.</p>
        <div className="set-actions">
          <Link to="/profiles" className="btn focusable">Switch profile</Link>
          <button type="button" className="btn focusable" onClick={logout}>Sign out</button>
        </div>
      </section>

      {!MOCK && (
        <section className="set-section" aria-labelledby="set-security">
          <h2 id="set-security">Sign-in and security</h2>
          <AccountSecurity />
        </section>
      )}
    </div>
  );
}
