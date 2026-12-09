// Marketing mock set: the mock API serves real open-movie titles with their posters instead of the generic sample library.
// Switch it on with `?mockset=marketing` in the page address (remembered for the tab) or `VITE_MOCKSET=marketing`.
// Artwork lives in web/public/mock-art/ and is credited in docs/site/marketing/CREDITS.md. Tests never set the flag.

function detect(): boolean {
  if (import.meta.env.VITE_MOCKSET === 'marketing') return true;
  try {
    const fromUrl = new URLSearchParams(window.location.search).get('mockset');
    if (fromUrl) window.sessionStorage.setItem('tachyon.mockset', fromUrl);
    return (fromUrl ?? window.sessionStorage.getItem('tachyon.mockset')) === 'marketing';
  } catch {
    return false;
  }
}

export const MARKETING = detect();

export const artUrls = (slug: string) => ({ poster: `/mock-art/${slug}-poster.webp`, backdrop: `/mock-art/${slug}-backdrop.webp` });

export interface Film {
  slug: string;
  title: string;
  year: number;
  runtimeMin: number;
  genres: string[];
  overview: string;
  bg: string;
  /** progress 0..1 when the film is "in progress" on the home screen */
  resume?: number;
}

/** Blender Foundation open movies (Creative Commons Attribution). Descriptions are written for this mock. */
export const FILMS: Film[] = [
  { slug: 'sintel', title: 'Sintel', year: 2010, runtimeMin: 15, genres: ['Animation', 'Fantasy'], bg: '#2b343b', overview: 'A young woman travels a hard, cold world in search of the baby dragon she once befriended.' },
  { slug: 'tears-of-steel', title: 'Tears of Steel', year: 2012, runtimeMin: 12, genres: ['Sci-Fi', 'Short'], bg: '#4d5a62', resume: 0.38, overview: 'In a ruined future Amsterdam, a small team tries to stop a robot uprising by going back to where it began.' },
  { slug: 'big-buck-bunny', title: 'Big Buck Bunny', year: 2008, runtimeMin: 10, genres: ['Animation', 'Comedy'], bg: '#2f5d8f', resume: 0.8, overview: 'A gentle giant rabbit has had enough of three bullying rodents and plans a very elaborate reply.' },
  { slug: 'elephants-dream', title: 'Elephants Dream', year: 2006, runtimeMin: 11, genres: ['Animation', 'Sci-Fi'], bg: '#39281b', resume: 0.21, overview: 'Two men wander through a strange machine, one eager to see everything and the other sure that nothing there can be trusted.' },
  { slug: 'cosmos-laundromat', title: 'Cosmos Laundromat', year: 2015, runtimeMin: 12, genres: ['Animation', 'Drama'], bg: '#5a3a5c', overview: 'A sheep who has given up meets a salesman with an offer: a chance to live other lives.' },
  { slug: 'spring', title: 'Spring', year: 2019, runtimeMin: 8, genres: ['Animation', 'Fantasy'], bg: '#3c5a7a', resume: 0.62, overview: 'A shepherd girl and her dog climb a mountain meadow, where an old ritual decides how the seasons turn.' },
  { slug: 'sprite-fright', title: 'Sprite Fright', year: 2021, runtimeMin: 11, genres: ['Animation', 'Comedy', 'Horror'], bg: '#244f63', overview: 'A camping trip in an English wood wakes up a crowd of mischievous mushroom sprites, in the style of an eighties horror comedy.' },
  { slug: 'charge', title: 'Charge', year: 2022, runtimeMin: 5, genres: ['Sci-Fi', 'Short'], bg: '#18284a', overview: 'In a bleak future a lone man with one power cell left is chased across a wasteland by a robot that wants it.' },
  { slug: 'caminandes-llamigos', title: 'Caminandes: Llamigos', year: 2016, runtimeMin: 3, genres: ['Animation', 'Comedy', 'Family'], bg: '#5b4a3a', overview: 'Koro the llama and his small friend Oti get into trouble over a cart full of berries.' },
  { slug: 'glass-half', title: 'Glass Half', year: 2015, runtimeMin: 3, genres: ['Animation', 'Short'], bg: '#455b6b', overview: 'Visitors to an empty gallery each see something different in the same piece of art.' },
];

export const SHORTS = new Set(['spring', 'charge', 'caminandes-llamigos', 'glass-half', 'tears-of-steel', 'big-buck-bunny']);

/** The one show: Caminandes is a real three-part series. */
export const CAMINANDES_EPISODES: Record<string, string> = { '1-1': 'Llama Drama', '1-2': 'Gran Dillama', '1-3': 'Llamigos' };
