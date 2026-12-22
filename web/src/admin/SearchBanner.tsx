import { useQuery } from '@tanstack/react-query';
import { Link } from 'react-router-dom';
import { api } from '../api/client';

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

/** Says when searching for requests is broken, which otherwise looks like nothing having been
 * released. `always` also shows it when only some indexers are failing. */
export default function SearchBanner({ always = false, link = true }: { always?: boolean; link?: boolean }) {
  // An older server doesn't have this; the banner just stays away
  const { data } = useQuery({
    queryKey: ['admin', 'search-health'],
    queryFn: () => api.get<SearchHealth>('/admin/requests/health'),
    refetchInterval: 60_000,
    retry: false,
  });
  const say = describe(data, always);
  if (!say) return null;
  return (
    <section className={`ad-update${say.broken ? ' ad-canary-banner' : ''}`} aria-label="Searching for requests" role="status">
      <div className="ad-update-head">
        <div>
          <strong>{say.title}</strong>
          <p className="ad-hint">{say.text}</p>
        </div>
        {link && (
          <div className="ad-head-actions">
            <Link to="/admin/requests" className="btn btn-sm focusable">Open Requests</Link>
          </div>
        )}
      </div>
    </section>
  );
}
