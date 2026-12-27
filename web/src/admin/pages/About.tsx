import { fmtDateTime, fmtUptime } from '../format';
import { usePageTitle } from '../../lib/usePageTitle';
import { useAbout } from '../api';
import { Async, Card, PageHeader } from '../ui';
import UpdatePollCard from '../UpdatePollCard';

export default function About() {
  usePageTitle('About');
  const q = useAbout();
  return (
    <>
      <PageHeader title="About" subtitle="What is running here." />
      <Async q={q}>
        {(a) => (
          <div className="ad-grid">
            <Card title={`${a.name} ${a.version}`} className="ad-span-2">
              <dl className="ad-kv ad-kv-grid">
                <div><dt>Version</dt><dd>{a.version}</dd></div>
                <div><dt>Licence</dt><dd>{a.license}</dd></div>
                <div><dt>Platform</dt><dd>{a.os} · {a.arch}</dd></div>
                <div><dt>Started</dt><dd>{fmtDateTime(a.startedAt)}</dd></div>
                <div><dt>Uptime</dt><dd>{fmtUptime(a.uptimeSecs)}</dd></div>
                <div><dt>Cache folder</dt><dd className="ad-mono">{a.cacheDir ?? '—'}</dd></div>
                <div><dt>Log buffer</dt><dd>{a.logBuffer.lines.toLocaleString('en-US')} of {a.logBuffer.capacity.toLocaleString('en-US')} lines</dd></div>
                <div><dt>Source code</dt><dd><a href={a.repository} className="ad-link focusable" target="_blank" rel="noreferrer">{a.repository.replace('https://', '')}</a></dd></div>
              </dl>
            </Card>
            <UpdatePollCard />
            <Card title="Catalog database">
              <p className="ad-mono ad-wrap">{a.database}</p>
            </Card>
          </div>
        )}
      </Async>
    </>
  );
}
