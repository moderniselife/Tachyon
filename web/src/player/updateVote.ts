// The update vote in the "restart coming" banner: what the server sends, and how the choices read
// in the viewer's own time zone. (The server's `at` is unix seconds: when a choice would install if
// the vote were decided now.)

export interface UpdateChoice {
  id: string;
  label: string;
  at: number;
  votes: number;
}

export interface UpdateNotice {
  state: 'voting' | 'decided' | 'urgent';
  closesAt: number;
  installAt: number | null;
  summary: string[];
  choices: UpdateChoice[];
  decided: string | null;
}

/** `/server/notice`: the restart that is about to happen, and the update vote, if any. */
export interface ServerNotice {
  restartAt: number | null;
  update: UpdateNotice | null;
}

/** A clock time in the viewer's own zone: "3:00 am". */
export function clock(atSecs: number, locale?: string): string {
  return new Date(atSecs * 1000).toLocaleTimeString(locale, { hour: 'numeric', minute: '2-digit' });
}

/** What a choice says on its button. "Tonight" and "Tomorrow" carry the viewer's local time, since
 *  the server's 3 am is in the admin's time zone. */
export function choiceText(c: UpdateChoice, locale?: string): string {
  if (c.id === 'night') return `Tonight · ${clock(c.at, locale)}`;
  if (c.id === 'tomorrow') return `Tomorrow · ${clock(c.at, locale)}`;
  return c.label;
}

/** The line under the choices, or instead of them once it is decided. */
export function updateLine(u: UpdateNotice, nowSecs: number, locale?: string): string {
  if (u.state === 'urgent') {
    const left = Math.max(0, (u.installAt ?? nowSecs) - nowSecs);
    return left > 0 ? `An urgent fix is going in, in ${left < 90 ? `${left} s` : `${Math.round(left / 60)} minutes`}. You'll carry on right where you are.` : 'An urgent fix is going in. You’ll carry on right where you are.';
  }
  if (u.state === 'decided' && u.installAt !== null) {
    return `The update goes in at ${clock(u.installAt, locale)}, or earlier if nobody is watching. You'll get a 30 second warning.`;
  }
  const mins = Math.max(0, Math.ceil((u.closesAt - nowSecs) / 60));
  return `A server update is waiting. When should it go in? Voting closes in ${mins} min.`;
}

/** Whether the banner has anything to vote on. */
export function canVote(u: UpdateNotice | null | undefined, nowSecs: number): u is UpdateNotice {
  return !!u && u.state === 'voting' && nowSecs < u.closesAt && u.choices.length > 0;
}
