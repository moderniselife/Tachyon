import { Fieldset, Toggle } from './ui';

export interface QuotaInput { limit: number; days: number }
export interface UserRequestPerms {
  requestMovies: boolean;
  requestSeries: boolean;
  autoApproveMovies: boolean;
  autoApproveSeries: boolean;
  manageRequests: boolean;
  reportIssues: boolean;
  manageIssues: boolean;
  movieQuota: QuotaInput | null;
  seriesQuota: QuotaInput | null;
}

export const defaultRequestPerms: UserRequestPerms = {
  requestMovies: true, requestSeries: true, autoApproveMovies: false, autoApproveSeries: false, manageRequests: false, reportIssues: true, manageIssues: false, movieQuota: null, seriesQuota: null,
};

/** Is the quota input a pair of whole numbers (or both empty)? Returns the value, or undefined when it isn't valid. */
export function parseQuota(limit: string, days: string): QuotaInput | null | undefined {
  if (!limit.trim() && !days.trim()) return null;
  const l = Number(limit);
  const d = Number(days);
  if (!Number.isInteger(l) || !Number.isInteger(d) || l < 1 || d < 1 || l > 1000 || d > 3650) return undefined;
  return { limit: l, days: d };
}

function Quota({ label, value, onChange }: { label: string; value: QuotaInput | null; onChange: (v: QuotaInput | null) => void }) {
  return (
    <div className="ad-inline">
      <label className="ad-field">
        <span className="ad-label">{label}</span>
        <input className="ad-input" inputMode="numeric" value={value?.limit ?? ''} placeholder="Server default" onChange={(e) => onChange(e.target.value ? { limit: Number(e.target.value) || 0, days: value?.days ?? 7 } : null)} />
      </label>
      {value && (
        <label className="ad-field">
          <span className="ad-label">per this many days</span>
          <input className="ad-input" inputMode="numeric" value={value.days} onChange={(e) => onChange({ limit: value.limit, days: Number(e.target.value) || 0 })} />
        </label>
      )}
    </div>
  );
}

/** What a person may request, who they can approve, and how much they may ask for. */
export function RequestPerms({ value, onChange, admin }: { value: UserRequestPerms; onChange: (v: UserRequestPerms) => void; admin: boolean }) {
  const set = (p: Partial<UserRequestPerms>) => onChange({ ...value, ...p });
  return (
    <Fieldset legend="Requests and issues" hint={admin ? 'Admins can do all of this. Quotas never apply to them.' : 'Managing requests also approves this person’s own requests and skips quotas.'}>
      <Toggle checked={value.requestMovies} onChange={(v) => set({ requestMovies: v })} label="Request films" />
      <Toggle checked={value.requestSeries} onChange={(v) => set({ requestSeries: v })} label="Request series" />
      <Toggle checked={value.autoApproveMovies} onChange={(v) => set({ autoApproveMovies: v })} label="Approve their film requests automatically" />
      <Toggle checked={value.autoApproveSeries} onChange={(v) => set({ autoApproveSeries: v })} label="Approve their series requests automatically" />
      <Toggle checked={value.manageRequests} onChange={(v) => set({ manageRequests: v })} label="Manage requests" description="Approve, decline and edit everyone’s requests." />
      <Toggle checked={value.reportIssues} onChange={(v) => set({ reportIssues: v })} label="Report issues" />
      <Toggle checked={value.manageIssues} onChange={(v) => set({ manageIssues: v })} label="Manage issues" description="See, comment on and resolve everyone’s issues." />
      <Quota label="Film requests allowed" value={value.movieQuota} onChange={(v) => set({ movieQuota: v })} />
      <Quota label="Season requests allowed" value={value.seriesQuota} onChange={(v) => set({ seriesQuota: v })} />
    </Fieldset>
  );
}
