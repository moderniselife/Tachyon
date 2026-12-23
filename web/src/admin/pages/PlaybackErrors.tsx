import { useState } from 'react';
import { usePageTitle } from '../../lib/usePageTitle';
import { useDownChannels, usePlaybackErrors } from '../api';
import { fmtDateTime, fmtRelative } from '../format';
import { namesLine, summaryLine, whereLine } from '../playbackErrors';
import { Async, Card, DataTable, Empty, PageHeader, Pill, useNow, type Column } from '../ui';
import type { DownChannel, PlaybackErrorGroup } from '../types';

const RANGES = [1, 7, 30];

/** What each error code means, in the words viewers see. */
const CODE_WORDS: Record<string, string> = {
  channel_unavailable: 'Channel not available',
  title_missing: 'Title missing',
  bad_gateway: 'Source answered with an error',
  health_check: 'Health check',
  internal: 'Server error',
};

export default function PlaybackErrors() {
  usePageTitle('Playback errors');
  const [days, setDays] = useState(7);
  const q = usePlaybackErrors(days);
  const down = useDownChannels();
  const now = useNow(30_000);
  const columns: Column<PlaybackErrorGroup>[] = [
    { key: 'class', header: 'Whose', cell: (g) => <Pill tone={g.class === 'bug' ? 'bad' : 'warn'}>{g.classLabel}</Pill> },
    {
      key: 'what',
      header: 'What went wrong',
      cell: (g) => (
        <div className="ad-cell-stack">
          <strong>{CODE_WORDS[g.code] ?? g.code}</strong>
          <span>{g.message}</span>
        </div>
      ),
    },
    {
      key: 'where',
      header: 'Where',
      cell: (g) => (
        <div className="ad-cell-stack">
          <span>{whereLine(g)}</span>
          <span>{namesLine(g)}</span>
        </div>
      ),
    },
    { key: 'count', header: 'Times', align: 'right', cell: (g) => g.count.toLocaleString() },
    { key: 'last', header: 'Last seen', cell: (g) => <span title={fmtDateTime(g.lastAt)}>{fmtRelative(g.lastAt, now)}</span> },
  ];
  const downColumns: Column<DownChannel>[] = [
    { key: 'ch', header: 'Channel', cell: (c) => <div className="ad-cell-stack"><strong>{c.number} {c.name}</strong><span>{c.tuner}</span></div> },
    { key: 'why', header: 'Last error', cell: (c) => c.lastError ?? '–' },
    { key: 'n', header: 'Times down', align: 'right', cell: (c) => c.timesDown },
    { key: 'back', header: 'Tried again', cell: (c) => <span title={fmtDateTime(c.downUntil)}>{fmtRelative(c.downUntil, now)}</span> },
  ];
  return (
    <>
      <PageHeader
        title="Playback errors"
        subtitle="The same error on different titles and channels is one row. Tachyon bugs come first; source problems are the channel's or provider's side."
        actions={
          <label className="ad-inline-select">
            <span className="sr-only">Show the last</span>
            <select value={days} onChange={(e) => setDays(Number(e.target.value))} className="focusable">
              {RANGES.map((d) => <option key={d} value={d}>{d === 1 ? 'Last day' : `Last ${d} days`}</option>)}
            </select>
          </label>
        }
      />
      <Async q={q} rows={6}>
        {(d) => (
          <div className="ad-stack">
            <Card>
              <p className="ad-health-line" role="status">{summaryLine(d.totals, d.groups, d.days)}</p>
            </Card>
            <Card title="Errors" pad={false}>
              <DataTable columns={columns} rows={d.groups} rowKey={(g) => g.key} caption="Playback errors, grouped" empty={<Empty>Nothing has failed to play.</Empty>} />
            </Card>
          </div>
        )}
      </Async>
      <Card title="Channels marked down" pad={false}>
        <p className="ad-hint">A channel whose source keeps failing (403, channel not found, I/O errors, no answer) is left out of the guide until it is checked again. One that works comes back at once.</p>
        <Async q={down} rows={3}>
          {(d) => <DataTable columns={downColumns} rows={d.items} rowKey={(c) => c.id} caption="Channels marked down" empty={<Empty>No channel is down.</Empty>} />}
        </Async>
      </Card>
    </>
  );
}
