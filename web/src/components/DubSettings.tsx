import { useAiStatus } from '../api/ai';
import { useDubLanguages, useSetDub, type DubMix } from '../api/dub';
import { useAuth } from '../lib/auth';

/** The profile's default AI dub (language and mix). Not shown when the server has no dubbing for this profile. */
export function DubSettings() {
  const ai = useAiStatus();
  const { profile } = useAuth();
  const langs = useDubLanguages(!!ai.data?.features.dubbing);
  const set = useSetDub();
  const d = langs.data;
  if (!ai.data?.features.dubbing || !d?.enabled || d.languages.length === 0) return null;
  const lang = d.preferred.language ?? '';
  return (
    <section className="set-section" aria-labelledby="set-dub">
      <h2 id="set-dub">AI dubbing</h2>
      <label className="set-field" htmlFor="set-dublang">
        <span>Dub films and shows into, for {profile?.name ?? 'this profile'}</span>
        <select id="set-dublang" className="field focusable" value={lang} disabled={set.isPending} onChange={(e) => set.mutate({ dubLanguage: e.target.value || null })}>
          <option value="">Original sound</option>
          {d.languages.map((l) => <option key={l.code} value={l.code}>{l.name}</option>)}
        </select>
      </label>
      <label className="set-field" htmlFor="set-dubmix">
        <span>How it sounds</span>
        <select id="set-dubmix" className="field focusable" value={d.preferred.mix} disabled={set.isPending || !lang} onChange={(e) => set.mutate({ dubMix: e.target.value as DubMix })}>
          {d.mixes.map((m) => <option key={m.id} value={m.id}>{m.name}</option>)}
        </select>
      </label>
      <p className="set-note">
        The voices are made by AI as you watch, so the first seconds of a film can take a moment to start. You can switch it off for one film in the player's Audio menu.
      </p>
      {set.isError && <p className="set-note" role="alert">Could not save that.</p>}
    </section>
  );
}
