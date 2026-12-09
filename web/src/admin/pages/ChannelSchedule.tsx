import { useState } from 'react';
import { Async, Card, Empty, Pill } from '../ui';
import { useReplan, useSchedule } from '../channelsApi';
import { durationText, entryName, shiftDay, timelineBlocks, type GuideEntry, type ScheduleDay } from '../channels';
import '../channels.css';

const timeOf = (iso: string) => new Date(iso).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', hour12: false });
export const todayIso = () => new Date().toLocaleDateString('en-CA');

/** A day of airings as a bar over 24 hours and a list with times. Provisional days are marked. */
export function Timeline({ items, provisional }: { items: GuideEntry[]; provisional?: boolean }) {
  const blocks = timelineBlocks(items);
  if (!blocks.length) return <Empty>Nothing is planned for this day.</Empty>;
  const start = new Date(items[0].startsAt).getTime();
  const hours = Array.from({ length: 5 }, (_, i) => new Date(start + i * 6 * 3_600_000));
  return (
    <div className="ad-stack">
      <div className="ch-timeline" role="img" aria-label={`${blocks.length} airings from ${timeOf(items[0].startsAt)}`}>
        {blocks.map((b, i) => (
          <div key={i} className={`ch-block ${b.entry.kind === 'gap' ? 'is-gap' : ''} ${provisional || b.entry.provisional ? 'is-prov' : ''}`} style={{ left: `${b.left}%`, width: `${b.width}%` }} title={`${timeOf(b.entry.startsAt)} ${entryName(b.entry)} (${durationText(b.minutes * 60_000)})`}>
            {b.width > 4 && entryName(b.entry)}
          </div>
        ))}
      </div>
      <div className="ch-hours" aria-hidden="true">{hours.map((h, i) => <span key={i}>{timeOf(h.toISOString())}</span>)}</div>
      <ol className="ch-airings">
        {items.map((e, i) => (
          <li key={i} className={e.kind === 'gap' ? 'is-gap' : ''}>
            <time dateTime={e.startsAt}>{timeOf(e.startsAt)} to {timeOf(e.endsAt)}</time>
            <span>
              {entryName(e)}
              {e.kind === 'content' && e.label && <small> · {e.label}</small>}
              {e.remote && <> <Pill tone="accent" title="On a friend’s Plex server">Friend server</Pill></>}
            </span>
            <small>{durationText(new Date(e.endsAt).getTime() - new Date(e.startsAt).getTime())}{e.provisional && ' · provisional'}</small>
          </li>
        ))}
      </ol>
    </div>
  );
}

function DayView({ d }: { d: ScheduleDay }) {
  return (
    <>
      <div className="ad-pills">
        {d.provisional ? <Pill tone="warn" title="The library is still changing, so this day may be planned again">Provisional</Pill> : <Pill tone="ok">Final</Pill>}
        {d.preview && <Pill title="Not saved yet: shown from the template as it would be planned">Preview</Pill>}
      </div>
      <Timeline items={d.items} provisional={d.provisional} />
    </>
  );
}

/** Day picker, timeline and replan for one saved channel. */
export function ChannelSchedule({ id }: { id: number }) {
  const [day, setDay] = useState(todayIso);
  const q = useSchedule(id, day, 1);
  const replan = useReplan();
  return (
    <Card
      title="Schedule"
      actions={<button type="button" className="btn btn-sm focusable" disabled={replan.isPending} onClick={() => replan.mutate(id)}>{replan.isPending ? 'Replanning…' : 'Replan this channel'}</button>}
    >
      <div className="ch-day-bar">
        <button type="button" className="btn btn-sm focusable" aria-label="Previous day" onClick={() => setDay((d) => shiftDay(d, -1))}>Previous</button>
        <input type="date" className="ad-input focusable" aria-label="Day" value={day} onChange={(e) => e.target.value && setDay(e.target.value)} />
        <button type="button" className="btn btn-sm focusable" aria-label="Next day" onClick={() => setDay((d) => shiftDay(d, 1))}>Next</button>
        <button type="button" className="btn btn-sm focusable" onClick={() => setDay(todayIso())}>Today</button>
      </div>
      <Async q={q}>{(s) => (s.days[0] ? <DayView d={s.days[0]} /> : <Empty>Nothing is planned for this day.</Empty>)}</Async>
    </Card>
  );
}
