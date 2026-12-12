import { useEffect, useState } from 'react';
import { api } from '../api/client';

/** Posters from this server's library, before anyone signs in (`GET /auth/backdrop`). */
export function useBackdropPosters(): string[] {
  const [posters, setPosters] = useState<string[]>([]);
  useEffect(() => {
    let off = false;
    api.get<{ posters: string[] }>('/auth/backdrop').then(
      (r) => !off && setPosters(r.posters ?? []),
      () => undefined,
    );
    return () => { off = true; };
  }, []);
  return posters;
}

/**
 * The sign-in screens' backdrop: columns of the library's posters, every other column staggered.
 * Each column shows different posters, so nothing repeats side by side.
 */
export function PosterWall({ columns = 9, perColumn = 4 }: { columns?: number; perColumn?: number }) {
  const posters = useBackdropPosters();
  if (posters.length === 0) return <div className="poster-wall is-empty" aria-hidden="true" />;
  const cols = Array.from({ length: columns }, (_, c) =>
    Array.from({ length: perColumn }, (_, r) => posters[(c * perColumn + r) * 7 % posters.length]),
  );
  return (
    <div className="poster-wall" aria-hidden="true">
      {cols.map((col, c) => (
        <div key={c} className={`poster-col ${c % 2 ? 'is-down' : 'is-up'}`}>
          {col.map((p, r) => <img key={r} src={`${p}?w=360`} alt="" loading="lazy" decoding="async" />)}
        </div>
      ))}
    </div>
  );
}
