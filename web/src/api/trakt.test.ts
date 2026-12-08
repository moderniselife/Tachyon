import { describe, expect, it } from 'vitest';
import { describeSync } from './trakt';

describe('describeSync', () => {
  it('handles no result and errors', () => {
    expect(describeSync(null)).toBe('Not synced yet.');
    expect(describeSync({ error: 'Trakt is unreachable' })).toBe('Failed: Trakt is unreachable');
  });
  it('counts what moved each way', () => {
    expect(describeSync({ importedMovies: 1, importedEpisodes: 12, exportedMovies: 0, exportedEpisodes: 0 })).toBe('Imported 1 film and 12 episodes · nothing to send');
    expect(describeSync({ importedMovies: 0, importedEpisodes: 1, exportedMovies: 2, exportedEpisodes: 0, watchlistAdded: 3 })).toBe(
      'Imported 0 films and 1 episode · sent 2 films and 0 episodes · 3 watchlist titles added',
    );
  });
});
