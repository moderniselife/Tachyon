import { useEffect, useState } from 'react';
import { useAuth } from '../lib/auth';
import { PROFILE_COLORS, PROFILE_ICONS, profileMark } from '../lib/profileLook';

/**
 * Edit profile: pick one of the account's profiles and change its name, colour and icon. The first profile starts
 * out named after the sign-in name; renaming it never changes how the account signs in.
 */
export function RenameProfile({ initialId }: { initialId?: string }) {
  const { profiles, profile, editProfile } = useAuth();
  const [id, setId] = useState(initialId ?? profile?.id ?? profiles[0]?.id ?? '');
  const chosen = profiles.find((p) => p.id === id) ?? profiles[0];
  const [name, setName] = useState(chosen?.name ?? '');
  const [msg, setMsg] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [color, setColor] = useState(chosen?.color ?? '');
  const [icon, setIcon] = useState(chosen?.icon ?? '');
  useEffect(() => {
    setName(chosen?.name ?? '');
    setColor(chosen?.color ?? '');
    setIcon(chosen?.icon ?? '');
  }, [chosen?.id, chosen?.name, chosen?.color, chosen?.icon]);
  if (!chosen) return null;
  // a profile with a rating limit can rename only itself (the server refuses the rest too)
  const mayRename = !profile?.maxRating || chosen.id === profile.id;
  const save = async () => {
    setBusy(true);
    setMsg(null);
    try {
      await editProfile(chosen.id, {
        ...(name.trim() !== chosen.name ? { name } : {}),
        ...(color !== (chosen.color ?? '') ? { color } : {}),
        ...(icon !== (chosen.icon ?? '') ? { icon } : {}),
      });
      setMsg('Saved.');
    } catch (err) {
      setMsg(err instanceof Error ? err.message : 'Could not save that.');
    } finally {
      setBusy(false);
    }
  };
  const changed = name.trim().length > 0 && (name.trim() !== chosen.name || color !== (chosen.color ?? '') || icon !== (chosen.icon ?? ''));
  return (
    <form className="rename-profile" onSubmit={(e) => { e.preventDefault(); if (changed) void save(); }}>
      {profiles.length > 1 && (
        <label className="set-field" htmlFor="rp-which">
          <span>Profile</span>
          <select id="rp-which" className="input focusable" value={chosen.id} onChange={(e) => { setId(e.target.value); setMsg(null); }}>
            {profiles.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
          </select>
        </label>
      )}
      <label className="set-field" htmlFor="rp-name">
        <span>Name</span>
        <input id="rp-name" className="input focusable" value={name} maxLength={40} disabled={!mayRename || busy} onChange={(e) => { setName(e.target.value); setMsg(null); }} />
      </label>
      <div className="set-field" role="group" aria-label="Colour">
        <span>Colour</span>
        <div className="pick-row">
          {PROFILE_COLORS.map((c) => (
            <button key={c} type="button" className={`pick-swatch focusable ${color === c ? 'is-on' : ''}`} style={{ background: c }} aria-pressed={color === c} aria-label={`Colour ${c}`} disabled={!mayRename || busy} onClick={() => { setColor(c); setMsg(null); }} />
          ))}
        </div>
      </div>
      <div className="set-field" role="group" aria-label="Icon">
        <span>Icon</span>
        <div className="pick-row">
          <button type="button" className={`pick-icon focusable ${icon === '' ? 'is-on' : ''}`} aria-pressed={icon === ''} aria-label="First letter of the name" disabled={!mayRename || busy} onClick={() => { setIcon(''); setMsg(null); }}>{profileMark({ name })}</button>
          {PROFILE_ICONS.map((i) => (
            <button key={i.icon} type="button" className={`pick-icon focusable ${icon === i.icon ? 'is-on' : ''}`} aria-pressed={icon === i.icon} aria-label={i.label} disabled={!mayRename || busy} onClick={() => { setIcon(i.icon); setMsg(null); }}>{i.icon}</button>
          ))}
        </div>
      </div>
      <span className="avatar pick-preview" aria-hidden="true" style={color ? { background: color, color: '#07080C', borderColor: 'transparent' } : undefined}>{profileMark({ name, icon })}</span>
      <button type="submit" className="btn focusable" disabled={!changed || !mayRename || busy}>Save</button>
      <p className="set-note" role="status">{msg ?? (mayRename ? 'Only the profile changes, not how you sign in.' : 'Switch to a profile without a limit to change the others.')}</p>
    </form>
  );
}
