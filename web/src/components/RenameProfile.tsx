import { useEffect, useState } from 'react';
import { useAuth } from '../lib/auth';

/**
 * Edit profile: pick one of the account's profiles and change its name. The first profile starts
 * out named after the sign-in name; renaming it never changes how the account signs in.
 */
export function RenameProfile({ initialId }: { initialId?: string }) {
  const { profiles, profile, renameProfile } = useAuth();
  const [id, setId] = useState(initialId ?? profile?.id ?? profiles[0]?.id ?? '');
  const chosen = profiles.find((p) => p.id === id) ?? profiles[0];
  const [name, setName] = useState(chosen?.name ?? '');
  const [msg, setMsg] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => setName(chosen?.name ?? ''), [chosen?.id, chosen?.name]);
  if (!chosen) return null;
  // a profile with a rating limit can rename only itself (the server refuses the rest too)
  const mayRename = !profile?.maxRating || chosen.id === profile.id;
  const save = async () => {
    setBusy(true);
    setMsg(null);
    try {
      await renameProfile(chosen.id, name);
      setMsg('Saved.');
    } catch (err) {
      setMsg(err instanceof Error ? err.message : 'Could not save that.');
    } finally {
      setBusy(false);
    }
  };
  const changed = name.trim() !== chosen.name && name.trim().length > 0;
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
      <button type="submit" className="btn focusable" disabled={!changed || !mayRename || busy}>Save name</button>
      <p className="set-note" role="status">{msg ?? (mayRename ? 'Only the profile name changes, not how you sign in.' : 'Switch to a profile without a limit to rename the others.')}</p>
    </form>
  );
}
