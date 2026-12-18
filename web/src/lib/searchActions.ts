import { useQueryClient } from '@tanstack/react-query';
import { useNavigate } from 'react-router-dom';
import { api } from '../api/client';
import { keys } from '../api/hooks';
import type { TitleDetail, TitleCard } from '../api/types';

/** Where a "Play" chip on a title goes: a film plays itself, a show its next (or resumed) episode, like the Title page's Play. */
export const playTargetId = (kind: string, id: string, next?: { id: string } | null): string => (kind === 'show' ? next?.id ?? id : id);

/** A request the chip may send straight away: films, albums and books. Shows (seasons) and artists (albums) open their page to choose. */
export const requestsInOneTap = (mediaType: 'movie' | 'tv'): boolean => mediaType === 'movie';

/** What the "Play" chips do: start playback now, without opening the page. */
export function usePlayChips() {
  const navigate = useNavigate();
  const qc = useQueryClient();
  const go = (id: string) => navigate(`/play/${id}`, { state: { t0: performance.now() } });
  return {
    /** A film or show: the show's next episode comes from its page data; if that can't be read, open the page instead. */
    title: async (item: Pick<TitleCard, 'id' | 'kind'>) => {
      if (item.kind !== 'show') return go(item.id);
      try {
        const t = await qc.fetchQuery({ queryKey: keys.title(item.id), queryFn: ({ signal }) => api.get<TitleDetail>(`/titles/${item.id}`, undefined, signal), staleTime: 30_000 });
        go(playTargetId('show', item.id, t.next));
      } catch {
        navigate(`/title/${item.id}`);
      }
    },
    /** An audiobook starts listening where it left off; an e-book opens in the reader. */
    book: (b: { id: string; kind: string }) => navigate(b.kind === 'audiobook' ? `/listen/${b.id}` : `/read/${b.id}`),
  };
}
