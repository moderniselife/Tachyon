import { useQuery } from '@tanstack/react-query';
import { Link } from 'react-router-dom';
import { api } from '../api/client';
import { Dot } from './ui';

export interface SearchHealth {
  state: 'ok' | 'partial' | 'broken';
  message: string | null;
}

/** What to say, or null to stay quiet. */
export function describe(d: SearchHealth | undefined, always: boolean): { title: string; text: string; broken: boolean } | null {
  if (!d?.message || (d.state !== 'broken' && !always)) return null;
  const broken = d.state === 'broken';
  return { broken, title: broken ? 'Requests can’t be found right now' : 'Some indexers are failing', text: d.message.replace(/^Some indexers are failing\. /, '') };
}

/** Whether searching for requests works. An older server doesn't have this, and then nothing is said. */
export const useSearchHealth = () =>
  useQuery({
    queryKey: ['admin', 'search-health'],
    queryFn: () => api.get<SearchHealth>('/admin/requests/health'),
    refetchInterval: 60_000,
    retry: false,
  });

/** Says when searching for requests is broken or some indexers are failing, which otherwise looks like
 * nothing having been released. The dashboard says it under "Needs you" instead. */
export default function SearchBanner() {
  const say = describe(useSearchHealth().data, true);
  if (!say) return null;
  return (
    <div role="status"><ul className="ad-needs" aria-label="Searching for requests">
      <li>
        <Dot tone={say.broken ? 'bad' : 'warn'} />
        <div className="ad-needs-text">
          <strong>{say.title}</strong>
          <span>{say.text}</span>
        </div>
        <div className="ad-needs-acts"><Link to="/admin/indexers" className="btn btn-sm focusable">Open Indexers</Link></div>
      </li>
    </ul></div>
  );
}
