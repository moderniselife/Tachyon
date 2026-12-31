import { useEffect, useState } from 'react';
import { api } from '../api/client';

/** Where the start of a play is, from `GET /sessions/{id}/start` (the labels come from the server,
 *  so every app says the same words). */
export interface StartStage {
  stage: number;
  steps: number;
  label: string;
  ready: boolean;
}

export const START_STAGE_POLL_MS = 1_500;

/** "Step 2 of 3 · Fetching the first part". No percentage: none of these steps can be measured. */
export function stepLine(s: StartStage): string {
  return `Step ${s.stage} of ${s.steps} · ${s.label}`;
}

/** The step a start is at while `active` (null: no answer, so the plain spinner stays). An older
 *  server has no such route: the first error ends the polling and nothing is shown. */
export function useStartStage(sessionId: string | null, active: boolean): StartStage | null {
  const [stage, setStage] = useState<StartStage | null>(null);
  useEffect(() => {
    if (!sessionId || !active) { setStage(null); return; }
    let stopped = false;
    let timer = 0;
    const poll = () => {
      api.get<StartStage>(`/sessions/${sessionId}/start`).then(
        (s) => {
          if (stopped) return;
          if (typeof s?.stage !== 'number' || typeof s?.steps !== 'number' || !s.label) return;
          setStage(s);
          if (!s.ready) timer = window.setTimeout(poll, START_STAGE_POLL_MS);
        },
        () => { /* an older server, or the session is gone: keep the plain spinner */ },
      );
    };
    poll();
    return () => { stopped = true; window.clearTimeout(timer); };
  }, [sessionId, active]);
  return active ? stage : null;
}
