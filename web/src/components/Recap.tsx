import { useAiStatus, useRecap } from '../api/ai';

/** "Previously on ..." for an episode, written from what this profile has watched (no spoilers). */
export function RecapCard({ episodeId, code }: { episodeId: string | undefined; code?: string }) {
  const status = useAiStatus();
  const on = !!status.data?.features.recap;
  const recap = useRecap(episodeId, on);
  if (!on || !episodeId) return null;
  if (recap.isPending) {
    return (
      <section className="recap-card is-loading" aria-label="Previously on" aria-busy="true">
        <h2 className="recap-h">Previously on&hellip;</h2>
        <div className="recap-skel" aria-hidden="true"><i /><i /><i style={{ width: '60%' }} /></div>
      </section>
    );
  }
  if (!recap.data?.available || !recap.data.text) return null;
  return (
    <section className="recap-card" aria-label="Previously on">
      <h2 className="recap-h">Previously on{code ? <span className="recap-code">before {code}</span> : null}</h2>
      <p className="recap-text">{recap.data.text}</p>
      <p className="recap-note">Only covers episodes you have watched. Written by AI.</p>
    </section>
  );
}
