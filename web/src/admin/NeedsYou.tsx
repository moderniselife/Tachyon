import type { ReactNode } from 'react';
import { Link } from 'react-router-dom';
import { fmtBytes } from '../lib/format';
import { useAttention } from './attention';
import { fmtCount, fmtRelative, type Tone } from './format';
import { failedProbes } from './health';
import { useTestSource } from './api';
import type { Dashboard } from './types';
import UpdateRow, { useUpdateNotice } from './UpdateBanner';
import { Card, Dot } from './ui';

function Need({ tone, title, children, actions }: { tone: Tone; title: string; children?: ReactNode; actions: ReactNode }) {
  return (
    <li>
      <Dot tone={tone} />
      <div className="ad-needs-text">
        <strong>{title}</strong>
        {children && <span>{children}</span>}
      </div>
      <div className="ad-needs-acts">{actions}</div>
    </li>
  );
}

const count = (n: number, one: string, many: string) => `${fmtCount(n)} ${n === 1 ? one : many}`;

/** The top of the dashboard: what is broken or waiting for the admin, worst first, each with its fix. */
export default function NeedsYou({ d }: { d: Dashboard }) {
  const a = useAttention();
  const test = useTestSource();
  const { update, dismiss } = useUpdateNotice();
  const down = d.sources.filter((s) => s.health === 'down');
  const oldest = a.waiting.reduce<(typeof a.waiting)[number] | null>((o, r) => (!o || r.createdAt < o.createdAt ? r : o), null);
  const review = a.proposals + a.matches;
  const none = !down.length && !a.searchBroken && !a.failedCheck && !a.waiting.length && !review && !a.languages && !d.unassigned.files && !update;
  return (
    <Card title="Needs you" pad={false}>
      {none ? (
        <p className="ad-empty">Nothing right now. Problems and approvals show up here.</p>
      ) : (
        <ul className="ad-needs">
          {down.map((s) => (
            <Need
              key={s.id}
              tone="bad"
              title={`${s.name} is down`}
              actions={
                <>
                  <button type="button" className="btn btn-sm focusable" disabled={test.isPending} onClick={() => test.mutate(s.name)}>{test.isPending && test.variables === s.name ? 'Testing…' : 'Test again'}</button>
                  <Link to="/admin/sources" className="btn btn-sm focusable">Sources</Link>
                </>
              }
            >
              Its files can’t play until it’s back.
            </Need>
          ))}
          {a.searchBroken && (
            <Need tone="bad" title={a.searchBroken.title} actions={<Link to="/admin/requests" className="btn btn-sm focusable">Open Requests</Link>}>
              {a.searchBroken.text}
            </Need>
          )}
          {a.failedCheck && (
            <Need tone="bad" title="The latest health check failed" actions={<Link to="/admin/health" className="btn btn-sm focusable">See details</Link>}>
              {failedProbes(a.failedCheck).map((p) => p.name).join(', ')}, {fmtRelative(a.failedCheck.at)}
            </Need>
          )}
          {oldest && (
            <Need tone="warn" title={`${count(a.waiting.length, 'request is', 'requests are')} waiting for approval`} actions={<Link to="/admin/requests" className="btn btn-sm focusable">Review</Link>}>
              {a.waiting.length > 1 ? 'The oldest is' : 'It’s'} from {oldest.user}, {fmtRelative(oldest.createdAt)}.
            </Need>
          )}
          {review > 0 && (
            <Need tone="warn" title={`${count(review, 'title', 'titles')} to check in Review`} actions={<Link to="/admin/review" className="btn btn-sm focusable">Review</Link>}>
              Unmatched, or maybe in the wrong place. Nothing changes until you decide.
            </Need>
          )}
          {a.languages > 0 && (
            <Need tone="warn" title={`${count(a.languages, 'copy is', 'copies are')} in the wrong language`} actions={<Link to="/admin/languages" className="btn btn-sm focusable">Choose</Link>}>
              A replacement was found and is waiting for your say.
            </Need>
          )}
          {d.unassigned.files > 0 && (
            <Need tone="warn" title={`${count(d.unassigned.titles, 'title isn’t', 'titles aren’t')} in any library`} actions={<Link to="/admin/libraries" className="btn btn-sm focusable">Fix rules</Link>}>
              {count(d.unassigned.files, 'file matches', 'files match')} none of your library rules ({fmtBytes(d.unassigned.bytes, 1)}).
            </Need>
          )}
          {update && <UpdateRow update={update} dismiss={dismiss} />}
        </ul>
      )}
    </Card>
  );
}
