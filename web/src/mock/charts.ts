// Mock Top 10s for screenshots: open films from the Blender studio standing in for a service's chart.
const films = ['sintel', 'tears-of-steel', 'big-buck-bunny', 'elephants-dream', 'cosmos-laundromat', 'spring', 'sprite-fright', 'charge', 'glass-half', 'caminandes-llamigos'];
const name = (s: string) => s.split('-').map((w) => w[0].toUpperCase() + w.slice(1)).join(' ');

function items(offset: number, have: (i: number) => boolean) {
  return films.map((_, i) => {
    const f = films[(i + offset) % films.length];
    return {
      rank: i + 1,
      mediaType: i % 3 === 0 ? 'movie' : 'tv',
      tmdbId: 1000 + i + offset * 10,
      title: name(f),
      year: 2024,
      overview: 'An open film from the Blender studio, standing in for a streaming chart.',
      poster: `/mock-art/${f}-poster.webp`,
      backdrop: `/mock-art/${f}-backdrop.webp`,
      titleId: have(i) ? f : null,
      // someone else asked for #3, you asked for #7, #8 is on your list
      ...(have(i) ? {} : i === 2 ? { requested: 'others' as const } : i === 6 ? { requested: 'mine' as const } : i === 7 ? { wanted: true } : {}),
    };
  });
}

/** Netflix lists each season on its own, so one show can be in a chart twice (US, Dec 2026: The Hunting Wives at 1 and 5). */
function withSecondSeason(list: ReturnType<typeof items>) {
  return list.map((it, i) => (i === 4 ? { ...list[1], rank: it.rank, season: `${list[1].title}: Season 1` } : it));
}

export function mockCharts(region: string | null) {
  const code = (region ?? 'AU').toUpperCase();
  const place = code === 'AU' ? 'Australia' : code === 'NZ' ? 'New Zealand' : code === 'US' ? 'the US' : 'the UK';
  const shift = ['AU', 'NZ', 'US', 'GB'].indexOf(code);
  const related = items(3, () => true).slice(0, 6);
  return {
    region: code,
    regions: [{ code: 'AU', name: 'Australia' }, { code: 'NZ', name: 'New Zealand' }, { code: 'US', name: 'United States' }, { code: 'GB', name: 'United Kingdom' }],
    building: false,
    charts: [
      { id: 'netflix-shows', name: `Top 10 shows on Netflix in ${place}`, service: 'netflix', kind: 'official', week: '2026-12-07', items: withSecondSeason(items(shift, (i) => i === 0 || i === 4)), related },
      { id: 'netflix-films', name: `Top 10 films on Netflix in ${place}`, service: 'netflix', kind: 'official', week: '2026-12-07', items: items(shift + 2, (i) => i === 1), related },
      { id: 'disney-shows', name: `Popular shows on Disney+ in ${place}`, service: 'disney', kind: 'popular', week: null, items: items(shift + 5, (i) => i < 2), related },
      { id: 'disney-films', name: `Popular films on Disney+ in ${place}`, service: 'disney', kind: 'popular', week: null, items: items(shift + 6, (i) => i === 3), related },
      { id: 'prime-shows', name: `Popular shows on Prime Video in ${place}`, service: 'prime', kind: 'popular', week: null, items: items(shift + 7, () => false), related },
      { id: 'prime-films', name: `Popular films on Prime Video in ${place}`, service: 'prime', kind: 'popular', week: null, items: items(shift + 8, () => false), related },
    ],
  };
}
