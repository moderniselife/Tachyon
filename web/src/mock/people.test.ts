import { describe, expect, it } from 'vitest';
import { trailerEmbedUrl } from '../components/TrailerModal';
import * as db from './data';
import { extrasFor, handlePeople } from './people';

describe('trailer embed', () => {
  it('uses the privacy-friendly YouTube domain and encodes the key', () => {
    const url = trailerEmbedUrl('aqz-KE-bpKQ');
    expect(url.startsWith('https://www.youtube-nocookie.com/embed/aqz-KE-bpKQ')).toBe(true);
    expect(trailerEmbedUrl('a/b')).toContain('/embed/a%2Fb');
  });
});

describe('mock people', () => {
  it('splits a filmography into library and not-in-library credits', () => {
    const r = handlePeople('GET', '/people/2');
    expect(r?.status).toBe(200);
    const p = r!.body as { name: string; filmography: { inLibrary: { titleId: string; card: unknown }[]; notInLibrary: { titleId: string | null }[] } };
    expect(p.name).toBe('Denis Villeneuve');
    expect(p.filmography.inLibrary.map((i) => i.titleId)).toEqual(['arrival', 'blade-runner-2049']);
    expect(p.filmography.inLibrary.every((i) => i.card)).toBe(true);
    expect(p.filmography.notInLibrary.every((i) => i.titleId === null)).toBe(true);
  });

  it('answers 404 for an unknown person and ignores other routes', () => {
    expect(handlePeople('GET', '/people/999')?.status).toBe(404);
    expect(handlePeople('GET', '/titles/arrival')).toBeNull();
  });

  it('adds cast, trailers, keywords and a collection link to title details', () => {
    const def = db.find('blade-runner-2049')!;
    const x = extrasFor(def);
    expect(x.cast?.[0].personId).toBe('3');
    expect(x.crew?.[0].job).toBe('Director');
    expect(x.trailers?.[0].key).toBeTruthy();
    expect(x.collection).toEqual({ id: '3', name: 'Blade Runner Collection' });
    expect(x.ratings?.rottenTomatoes).toBe(92);
    expect(x.moreLikeThis?.every((t) => t.id !== def.id)).toBe(true);
    // Shows carry no external ratings.
    expect(extrasFor(db.find('severance')!).ratings).toBeUndefined();
  });
});
