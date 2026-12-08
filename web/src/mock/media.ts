// Mock music, photos and books for `npm run dev:mock`. Mirrors the endpoints in docs/api.md
// ("Music, photos and books"). Audio and images are synthesised in the browser (see installMediaOverride).
import type {
  AlbumCard, AlbumDetail, ArtistCard, ArtistDetail, Art, BookCard, BookDetail, ChapterDto, PartDto, PhotoBucket, PhotoCard, PhotoDetail, PhotoFolder, QueueItem, QueueRequest,
  SeriesCard, TrackDto,
} from '../api/types';
import { setMediaOverride } from '../api/client';
import { hash } from './data';

interface Reply { status: number; body?: unknown }
const ok = (body?: unknown): Reply => ({ status: 200, body });
const nf = (what: string): Reply => ({ status: 404, body: { error: { code: 'not_found', message: `${what} not found` } } });

const PAL: [string, string][] = [
  ['#1B1F3B', '#F0B35A'], ['#B3263A', '#FFF4E6'], ['#7FB7E6', '#0D2A4A'], ['#2A1A14', '#F0B35A'], ['#1E3A3A', '#E7F6F2'], ['#F2E14C', '#14140F'],
  ['#2B2B2E', '#E5484D'], ['#F3C9B9', '#6B1F2A'], ['#0F1B2E', '#9CC5FF'], ['#F08A24', '#1A1206'], ['#2F6FD6', '#FFFFFF'], ['#16423C', '#BFF3E0'],
];
const art = (seed: string): Art => {
  const [bg, ink] = PAL[hash(seed) % PAL.length];
  return { poster: null, backdrop: null, thumb: null, bg, ink };
};
const rnd = (seed: string) => {
  let s = hash(seed) || 1;
  return () => {
    s ^= s << 13; s >>>= 0; s ^= s >>> 17; s ^= s << 5; s >>>= 0;
    return s / 4294967296;
  };
};

// ---- music -------------------------------------------------------------------------------------

const ARTISTS = ['Aurora Vale', 'The Night Drivers', 'Mira Okafor', 'Halcyon Field', 'Pale Harbour', 'Juno & the Static', 'Kestrel Quartet', 'Low Orbit', 'Santiago Reyes', 'Wren Ellis'];
const ALBUM_WORDS = ['Afterglow', 'Slow Static', 'Paper Cities', 'Tidal', 'Neon Hymns', 'Weather Report', 'Small Hours', 'Glass Garden', 'Northbound', 'Echo Chamber', 'Sunday Drive', 'Violet Hour'];
const TRACK_WORDS = ['Opening', 'Lanterns', 'Parallel', 'Drift', 'Signal', 'Harbour Lights', 'Runaway', 'Interlude', 'Golden', 'Static Bloom', 'Undertow', 'Closing Time', 'Skyline', 'Ember', 'Quiet Storm'];
const GENRES = ['Indie', 'Electronic', 'Jazz', 'Folk', 'Ambient', 'Rock'];

interface MTrack extends TrackDto { dur: number }
const albums: AlbumDetail[] = [];
const tracksById = new Map<string, MTrack>();
ARTISTS.forEach((name, ai) => {
  const n = 2 + (ai % 3);
  for (let k = 0; k < n; k++) {
    const r = rnd(`${name}${k}`);
    const id = `al${ai}-${k}`;
    const title = `${ALBUM_WORDS[(ai * 3 + k * 5) % ALBUM_WORDS.length]}${k > 1 ? ' II' : ''}`;
    const count = 7 + Math.floor(r() * 6);
    const discs = ai === 6 && k === 0 ? 2 : 1;
    const tracks: MTrack[] = [];
    for (let t = 0; t < count; t++) {
      const dur = 150 + Math.floor(r() * 170);
      const disc = discs === 2 && t >= count / 2 ? 2 : 1;
      const tr: MTrack = {
        id: `t${ai}-${k}-${t}`, title: `${TRACK_WORDS[(t * 7 + ai + k) % TRACK_WORDS.length]}${t >= TRACK_WORDS.length ? ' Reprise' : ''}`, artist: name, albumArtist: name, artistId: `ar${ai}`,
        album: title, albumId: id, disc, track: disc === 2 ? t - Math.ceil(count / 2) + 1 : t + 1, durationMs: dur * 1000, codec: ai % 4 === 3 ? 'flac' : 'mp3',
        bitrateKbps: ai % 4 === 3 ? 940 : 256, sampleRate: 44100, channels: 2, bitDepth: ai % 4 === 3 ? 16 : null, year: 2008 + ai + k, genre: GENRES[ai % GENRES.length], art: null, dur,
      };
      tracks.push(tr);
      tracksById.set(tr.id, tr);
    }
    const total = tracks.reduce((s, t) => s + (t.durationMs ?? 0), 0);
    albums.push({
      id, title, artist: name, artistId: `ar${ai}`, year: 2008 + ai + k, genre: GENRES[ai % GENRES.length], compilation: false, trackCount: count, durationMs: total, art: art(title + name),
      meta: `${2008 + ai + k} · ${count} tracks`, discs, tracks,
    });
  }
});
const card = (a: AlbumDetail): AlbumCard => { const { discs: _d, tracks: _t, ...c } = a; return c; };
const artistCards: ArtistCard[] = ARTISTS.map((name, ai) => {
  const mine = albums.filter((a) => a.artistId === `ar${ai}`);
  return { id: `ar${ai}`, name, albumCount: mine.length, trackCount: mine.reduce((s, a) => s + a.trackCount, 0), art: art(name), meta: `${mine.length} albums · ${mine.reduce((s, a) => s + a.trackCount, 0)} tracks` };
});

const page = <T,>(items: T[], q: URLSearchParams) => {
  const limit = Math.min(200, Math.max(1, Number(q.get('limit')) || 60));
  const offset = Number(q.get('cursor')) || 0;
  return { items: items.slice(offset, offset + limit), nextCursor: offset + limit < items.length ? String(offset + limit) : null };
};

function queueOf(req: QueueRequest): { items: QueueItem[]; index: number } | null {
  let list: MTrack[] = [];
  if (req.playlistId) list = mockPlaylistTracks(req.playlistId).map((i) => tracksById.get(i)).filter((t): t is MTrack => !!t);
  else if (req.albumId) list = albums.find((a) => a.id === req.albumId)?.tracks as MTrack[] ?? [];
  else if (req.artistId) list = albums.filter((a) => a.artistId === req.artistId).flatMap((a) => a.tracks as MTrack[]);
  else if (req.trackIds) list = req.trackIds.map((i) => tracksById.get(i)).filter((t): t is MTrack => !!t);
  else if (req.libraryId) list = albums.flatMap((a) => a.tracks as MTrack[]);
  else return null;
  if (req.shuffle) {
    const r = rnd(String(Date.now()));
    list = list.slice();
    for (let i = list.length - 1; i > 0; i--) { const j = Math.floor(r() * (i + 1)); [list[i], list[j]] = [list[j], list[i]]; }
  }
  if (req.limit) list = list.slice(0, req.limit);
  const playable = new Set(req.profile?.audioCodecs ?? ['mp3', 'aac', 'flac']);
  const items: QueueItem[] = list.map((t, i) => {
    const { dur: _dur, ...dto } = t;
    const direct = !t.codec || playable.has(t.codec);
    const next = list[i + 1];
    return {
      ...dto, url: `/api/v1/music/tracks/${t.id}/stream${direct ? '' : '?codec=opus'}`, mime: direct ? (t.codec === 'flac' ? 'audio/flac' : 'audio/mpeg') : 'audio/ogg',
      method: direct ? 'direct' : 'transcode', continuesToNext: !!next && next.albumId === t.albumId && !req.shuffle, replayGain: { trackGain: -6.2, trackPeak: 0.97, albumGain: -6.9, albumPeak: 0.99 },
      gapless: direct ? { encoderDelay: 1105, encoderPadding: 1152, sampleRate: 44100 } : null,
    };
  });
  const start = req.startTrackId ? Math.max(0, items.findIndex((t) => t.id === req.startTrackId)) : 0;
  return { items, index: start };
}

// ---- photos ------------------------------------------------------------------------------------

const FOLDERS = ['Trips/Lisbon 2025', 'Trips/Iceland', 'Family/Birthdays', 'Family/Christmas', 'Everyday'];
const SIZES: [number, number][] = [[4032, 3024], [3024, 4032], [4000, 3000], [6000, 4000], [3000, 3000], [5472, 3648], [4032, 2268], [8000, 2400]];
const photos: PhotoDetail[] = (() => {
  const out: PhotoDetail[] = [];
  const r = rnd('photos');
  let at = new Date(Date.UTC(2026, 10, 28, 18, 0, 0)).getTime();
  for (let i = 0; i < 360; i++) {
    at -= (r() * 1.4 + 0.3) * 86400000;
    const t = new Date(at);
    const [w, h] = SIZES[Math.floor(r() * SIZES.length)];
    const folder = FOLDERS[Math.floor(r() * FOLDERS.length)];
    const id = `ph${i}`;
    out.push({
      id, takenAt: t.toISOString().replace(/\.\d+Z$/, 'Z'), takenExif: r() > 0.08, width: w, height: h, folder, name: `IMG_${String(4000 + i)}.jpg`, thumb: `/api/v1/photos/${id}/thumb`,
      path: `photos/${folder}/IMG_${4000 + i}.jpg`, sizeBytes: Math.round(w * h * 0.35), cameraMake: 'Fujifilm', cameraModel: 'X-T4', lens: 'XF 35mm F1.4 R', iso: [125, 200, 400, 800, 1600][Math.floor(r() * 5)],
      fNumber: [1.4, 2, 2.8, 4, 5.6][Math.floor(r() * 5)], exposure: ['1/60', '1/125', '1/250', '1/500', '1/1000'][Math.floor(r() * 5)], focalLength: 35,
      gps: r() > 0.5 ? { latitude: 38.7223 + r() * 0.1, longitude: -9.1393 + r() * 0.1, altitude: 20 } : null, orientation: 1, exif: {},
      original: `/api/v1/photos/${id}/image`, large: `/api/v1/photos/${id}/image?w=1920`,
    });
  }
  return out;
})();
const photoCard = (p: PhotoDetail): PhotoCard => ({ id: p.id, takenAt: p.takenAt, takenExif: p.takenExif, width: p.width, height: p.height, folder: p.folder, name: p.name, thumb: p.thumb });

// ---- books -------------------------------------------------------------------------------------

const EBOOKS: [string, string, string?, number?][] = [
  ['The Long Tide', 'Ada Marlowe'], ['A Field Guide to Quiet', 'Ilse Brandt'], ['Orbital Mechanics for Gardeners', 'Tomas Reyes'], ['The Lamplighter', 'Ada Marlowe', 'Harbour Trilogy', 1],
  ['The Salt Road', 'Ada Marlowe', 'Harbour Trilogy', 2], ['Glass Meridian', 'Priya Nair'], ['Letters to a Young Engineer', 'Hugo Weiss'], ['Nine Rivers', 'Chen Yu'], ['The Cartographer\'s Apprentice', 'Ilse Brandt'],
  ['Small Gods of the Suburbs', 'Dana Kerr'], ['Understanding Distributed Systems', 'M. Okafor'], ['The Winter Archive', 'Priya Nair'],
];
const COMICS: [string, string, number][] = [['Saga', 'Brian K. Vaughan', 1], ['Saga', 'Brian K. Vaughan', 2], ['Saga', 'Brian K. Vaughan', 3], ['Monstress', 'Marjorie Liu', 1], ['Monstress', 'Marjorie Liu', 2], ['Paper Girls', 'Brian K. Vaughan', 1], ['Locke & Key', 'Joe Hill', 1], ['Sandman', 'Neil Gaiman', 1]];
const AUDIO: [string, string, number][] = [['Project Hail Mary', 'Andy Weir', 16], ['The Hobbit', 'J.R.R. Tolkien', 11], ['Educated', 'Tara Westover', 9], ['Dune', 'Frank Herbert', 21], ['The Martian', 'Andy Weir', 12]];

type MBook = BookDetail;
const books: MBook[] = [];
const progress = new Map<string, { position: string; percent: number; finished: boolean; updatedAt: string }>();
const addBook = (b: Partial<MBook> & Pick<MBook, 'id' | 'kind' | 'title' | 'format'>) => {
  const full: MBook = {
    author: null, series: null, seriesIndex: null, year: 2016 + (hash(b.id) % 9), pages: null, durationMs: null, art: art(b.title), meta: '', progress: null, finished: false, description: null,
    publisher: null, language: 'en', isbn: null, fileUrl: null, mime: 'application/octet-stream', pagesUrl: null, chapters: [], parts: [], resume: null, ...b,
  };
  books.push(full);
};
EBOOKS.forEach(([title, author, series, idx], i) => addBook({
  id: `bk${i}`, kind: 'ebook', title, author, series: series ?? null, seriesIndex: idx ?? null, format: 'epub', mime: 'application/epub+zip', fileUrl: `/api/v1/books/bk${i}/file`, meta: author,
  description: `${title} is a mock book for the Tachyon dev server. Open it to try the reader: it is a tiny generated EPUB with three chapters.`, publisher: 'Mock House',
}));
addBook({ id: 'bkpdf', kind: 'ebook', title: 'Tachyon Handbook', author: 'The Tachyon Project', format: 'pdf', mime: 'application/pdf', fileUrl: '/api/v1/books/bkpdf/file', pages: 42, meta: 'The Tachyon Project' });
COMICS.forEach(([title, author, n], i) => addBook({
  id: `cm${i}`, kind: 'comic', title: `${title} #${n}`, author, series: title, seriesIndex: n, format: 'cbz', mime: 'application/vnd.comicbook+zip', fileUrl: `/api/v1/books/cm${i}/file`,
  pages: 24, pagesUrl: `/api/v1/books/cm${i}/pages/{n}`, meta: `${title} #${n}`,
}));
AUDIO.forEach(([title, author, hours], i) => {
  const parts: PartDto[] = [];
  const chapters: ChapterDto[] = [];
  const nParts = 3;
  const partMs = Math.round((hours * 3600000) / nParts);
  for (let p = 0; p < nParts; p++) parts.push({ index: p, title: `Part ${p + 1}`, durationMs: partMs, startMs: p * partMs, url: `/api/v1/books/ab${i}/parts/${p}`, mime: 'audio/mpeg' });
  for (let c = 0; c < 9; c++) chapters.push({ index: c, title: `Chapter ${c + 1}`, startMs: Math.round((c * hours * 3600000) / 9), endMs: Math.round(((c + 1) * hours * 3600000) / 9) });
  addBook({ id: `ab${i}`, kind: 'audiobook', title, author, format: 'm4b', mime: 'audio/mpeg', durationMs: hours * 3600000, parts, chapters, meta: `${author} · ${hours}h`, description: `${title}, narrated. Mock audio is a short tone.` });
});
// a little history so "Continue" has something in it
const seed = (id: string, percent: number, position: string, finished = false) => progress.set(id, { position, percent, finished, updatedAt: new Date(Date.now() - 3600000).toISOString() });
seed('bk0', 0.42, ''); seed('cm0', 0.5, '11'); seed('ab0', 0.18, String(Math.round(0.18 * 16 * 3600000))); seed('bk1', 1, '', true);

const withProgress = (b: MBook): MBook => {
  const p = progress.get(b.id);
  return { ...b, progress: p ? p.percent : null, finished: !!p?.finished, resume: p ?? null };
};
const bookCard = (b: MBook): BookCard => {
  const { description: _a, publisher: _b, language: _c, isbn: _d, fileUrl: _e, mime: _f, pagesUrl: _g, chapters: _h, parts: _i, resume: _j, ...c } = withProgress(b);
  return c;
};

// ---- synthesised media -------------------------------------------------------------------------

function wavUrl(seconds: number, freq: number): string {
  const rate = 8000;
  const n = rate * seconds;
  const buf = new ArrayBuffer(44 + n);
  const v = new DataView(buf);
  const w = (o: number, s: string) => [...s].forEach((c, i) => v.setUint8(o + i, c.charCodeAt(0)));
  w(0, 'RIFF'); v.setUint32(4, 36 + n, true); w(8, 'WAVE'); w(12, 'fmt '); v.setUint32(16, 16, true); v.setUint16(20, 1, true); v.setUint16(22, 1, true);
  v.setUint32(24, rate, true); v.setUint32(28, rate, true); v.setUint16(32, 1, true); v.setUint16(34, 8, true); w(36, 'data'); v.setUint32(40, n, true);
  for (let i = 0; i < n; i++) {
    const env = Math.min(1, i / 400, (n - i) / 400);
    v.setUint8(44 + i, 128 + Math.round(18 * env * (Math.sin((2 * Math.PI * freq * i) / rate) + 0.5 * Math.sin((2 * Math.PI * freq * 1.5 * i) / rate))));
  }
  return URL.createObjectURL(new Blob([buf], { type: 'audio/wav' }));
}

const svgUrl = (svg: string) => `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
function photoSvg(id: string, w: number, h: number, label = ''): string {
  const r = rnd(id);
  const hue = Math.floor(r() * 360);
  const hue2 = (hue + 40 + Math.floor(r() * 60)) % 360;
  const horizon = Math.round(h * (0.5 + r() * 0.2));
  return svgUrl(
    `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}"><defs><linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="hsl(${hue} 60% 62%)"/><stop offset="1" stop-color="hsl(${hue2} 55% 30%)"/></linearGradient></defs>` +
      `<rect width="${w}" height="${h}" fill="url(#g)"/><circle cx="${Math.round(w * (0.2 + r() * 0.6))}" cy="${Math.round(horizon * 0.55)}" r="${Math.round(Math.min(w, h) * 0.09)}" fill="hsl(${hue} 90% 88% / .85)"/>` +
      `<path d="M0 ${horizon} Q ${w * 0.3} ${horizon - h * 0.12} ${w * 0.55} ${horizon} T ${w} ${horizon - h * 0.04} V ${h} H 0z" fill="hsl(${hue2} 45% 18% / .85)"/>${label ? `<text x="50%" y="94%" text-anchor="middle" fill="#fff" fill-opacity=".7" font-size="${Math.round(h / 22)}" font-family="sans-serif">${label}</text>` : ''}</svg>`,
  );
}

let tone: string | null = null;
let tone2: string | null = null;
/** Make the mock's media URLs loadable: tones for audio, generated pictures for photos and comic pages. */
export function installMediaOverride(): void {
  setMediaOverride((url) => {
    let m: RegExpExecArray | null;
    const path = url.split('?')[0];
    if (/\/music\/tracks\/[^/]+\/stream$/.test(path)) return (tone ??= wavUrl(24, 330));
    if (/\/books\/[^/]+\/parts\/\d+$/.test(path)) return (tone2 ??= wavUrl(24, 220));
    if ((m = /\/photos\/([^/]+)\/(thumb|image)$/.exec(path))) {
      const p = photos.find((x) => x.id === m![1]);
      if (!p) return null;
      const big = m[2] === 'image';
      const s = (big ? 1200 : 360) / Math.max(p.width ?? 1, p.height ?? 1);
      return photoSvg(p.id, Math.round((p.width ?? 4) * s), Math.round((p.height ?? 3) * s), big ? p.name : '');
    }
    if ((m = /\/books\/([^/]+)\/pages\/(\d+)$/.exec(path))) return photoSvg(`${m[1]}-${m[2]}`, 800, 1200, `Page ${Number(m[2]) + 1}`);
    return null;
  });
}

// A minimal EPUB (stored zip) so the reader has something to open.
function crc32(b: Uint8Array): number {
  let c = ~0;
  for (let i = 0; i < b.length; i++) {
    c ^= b[i];
    for (let k = 0; k < 8; k++) c = (c >>> 1) ^ (0xedb88320 & -(c & 1));
  }
  return ~c >>> 0;
}
function zipStored(files: [string, string][]): Uint8Array {
  const enc = new TextEncoder();
  const parts: Uint8Array[] = [];
  const central: Uint8Array[] = [];
  let offset = 0;
  for (const [name, text] of files) {
    const n = enc.encode(name);
    const d = enc.encode(text);
    const crc = crc32(d);
    const lh = new DataView(new ArrayBuffer(30));
    lh.setUint32(0, 0x04034b50, true); lh.setUint16(4, 20, true); lh.setUint32(14, crc, true); lh.setUint32(18, d.length, true); lh.setUint32(22, d.length, true); lh.setUint16(26, n.length, true);
    const local = new Uint8Array(30 + n.length + d.length);
    local.set(new Uint8Array(lh.buffer), 0); local.set(n, 30); local.set(d, 30 + n.length);
    const ch = new DataView(new ArrayBuffer(46));
    ch.setUint32(0, 0x02014b50, true); ch.setUint16(4, 20, true); ch.setUint16(6, 20, true); ch.setUint32(16, crc, true); ch.setUint32(20, d.length, true); ch.setUint32(24, d.length, true);
    ch.setUint16(28, n.length, true); ch.setUint32(42, offset, true);
    const cen = new Uint8Array(46 + n.length);
    cen.set(new Uint8Array(ch.buffer), 0); cen.set(n, 46);
    parts.push(local);
    central.push(cen);
    offset += local.length;
  }
  const cenSize = central.reduce((s, c) => s + c.length, 0);
  const end = new DataView(new ArrayBuffer(22));
  end.setUint32(0, 0x06054b50, true); end.setUint16(8, files.length, true); end.setUint16(10, files.length, true); end.setUint32(12, cenSize, true); end.setUint32(16, offset, true);
  const all = [...parts, ...central, new Uint8Array(end.buffer)];
  const out = new Uint8Array(all.reduce((s, p) => s + p.length, 0));
  let o = 0;
  for (const p of all) { out.set(p, o); o += p.length; }
  return out;
}
function epubFor(b: MBook): Uint8Array {
  const chapter = (n: number) => `<?xml version="1.0" encoding="utf-8"?><html xmlns="http://www.w3.org/1999/xhtml"><head><title>Chapter ${n}</title></head><body><h1>Chapter ${n}</h1>${Array.from({ length: 14 }, (_, i) => `<p>${b.title}, chapter ${n}, paragraph ${i + 1}. The tide came in slowly, the way it always did, folding over the stones and leaving a thin line of foam where the harbour wall began. Nobody on the quay looked up.</p>`).join('')}</body></html>`;
  return zipStored([
    ['mimetype', 'application/epub+zip'],
    ['META-INF/container.xml', '<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>'],
    ['content.opf', `<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">${b.id}</dc:identifier><dc:title>${b.title}</dc:title><dc:creator>${b.author ?? ''}</dc:creator><dc:language>en</dc:language></metadata><manifest><item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/><item id="c1" href="c1.xhtml" media-type="application/xhtml+xml"/><item id="c2" href="c2.xhtml" media-type="application/xhtml+xml"/><item id="c3" href="c3.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="c1"/><itemref idref="c2"/><itemref idref="c3"/></spine></package>`],
    ['nav.xhtml', '<?xml version="1.0"?><html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><head><title>Contents</title></head><body><nav epub:type="toc"><ol><li><a href="c1.xhtml">Chapter 1</a></li><li><a href="c2.xhtml">Chapter 2</a></li><li><a href="c3.xhtml">Chapter 3</a></li></ol></nav></body></html>'],
    ['c1.xhtml', chapter(1)], ['c2.xhtml', chapter(2)], ['c3.xhtml', chapter(3)],
  ]);
}

// ---- routes ------------------------------------------------------------------------------------

export function handleMedia(method: string, path: string, q: URLSearchParams, body: unknown): (Reply | Response) | null {
  let m: RegExpExecArray | null;
  const text = (s: string | null) => (s ?? '').toLowerCase();

  if (method === 'GET' && path === '/music/artists') {
    const s = text(q.get('q'));
    return ok(page(artistCards.filter((a) => !s || a.name.toLowerCase().includes(s)), q));
  }
  if (method === 'GET' && (m = /^\/music\/artists\/([^/]+)$/.exec(path))) {
    const a = artistCards.find((x) => x.id === m![1]);
    if (!a) return nf('Artist');
    const d: ArtistDetail = { ...a, albums: albums.filter((x) => x.artistId === a.id).map(card) };
    return ok(d);
  }
  if (method === 'GET' && path === '/music/albums') {
    const s = text(q.get('q'));
    const sort = q.get('sort') ?? 'title';
    const list = albums.filter((a) => !s || a.title.toLowerCase().includes(s) || a.artist.toLowerCase().includes(s)).map(card);
    list.sort((a, b) => (sort === 'year' ? (b.year ?? 0) - (a.year ?? 0) : sort === 'artist' ? a.artist.localeCompare(b.artist) : sort === 'added' ? b.id.localeCompare(a.id) : a.title.localeCompare(b.title)));
    return ok(page(list, q));
  }
  if (method === 'GET' && (m = /^\/music\/albums\/([^/]+)$/.exec(path))) {
    const a = albums.find((x) => x.id === m![1]);
    return a ? ok({ ...a, tracks: a.tracks.map(({ ...t }) => { delete (t as Partial<MTrack>).dur; return t; }) }) : nf('Album');
  }
  if (method === 'GET' && (m = /^\/music\/tracks\/([^/]+)$/.exec(path))) {
    const t = tracksById.get(m[1]);
    return t ? ok({ ...t, lyrics: null, replayGain: null, gapless: { encoderDelay: 1105, encoderPadding: 1152, sampleRate: 44100 }, mbid: null, path: `music/${t.artist}/${t.album}/${t.title}.mp3` }) : nf('Track');
  }
  if (method === 'GET' && (m = /^\/music\/tracks\/([^/]+)\/lyrics$/.exec(path))) {
    const t = tracksById.get(m[1]);
    if (!t) return nf('Track');
    const words = ['Lights come up over the harbour', 'Every window catching fire', 'We said we would never leave here', 'Hold the line a little longer', '', 'Lights come up over the harbour', 'And the night goes quiet again'];
    return ok({ synced: words.map((text, i) => ({ ms: 4000 + i * 4500, text })), plain: words.join('\n'), source: 'lrclib', instrumental: false });
  }
  if (method === 'GET' && path === '/music/search') {
    const s = text(q.get('q'));
    return ok({
      artists: artistCards.filter((a) => a.name.toLowerCase().includes(s)).slice(0, 6),
      albums: albums.filter((a) => a.title.toLowerCase().includes(s) || a.artist.toLowerCase().includes(s)).slice(0, 12).map(card),
      tracks: [...tracksById.values()].filter((t) => t.title.toLowerCase().includes(s)).slice(0, 20).map(({ dur: _d, ...t }) => t),
    });
  }
  if (path.startsWith('/music/playlists')) {
    const r = handleMusicPlaylists(method, path, body, tracksById as unknown as Map<string, Record<string, unknown>>);
    if (r) return r;
  }
  if (method === 'POST' && path === '/music/queue') {
    const r = queueOf((body ?? {}) as QueueRequest);
    return r ? ok(r) : { status: 400, body: { error: { code: 'bad_request', message: 'Say what to queue' } } };
  }

  if (method === 'GET' && path === '/photos/months' || method === 'GET' && path === '/photos/days') {
    const len = path.endsWith('months') ? 7 : 10;
    const counts = new Map<string, number>();
    for (const p of photos) counts.set(p.takenAt.slice(0, len), (counts.get(p.takenAt.slice(0, len)) ?? 0) + 1);
    const month = q.get('month');
    const out: PhotoBucket[] = [...counts].filter(([k]) => !month || k.startsWith(month)).map(([key, count]) => ({ key, count })).sort((a, b) => b.key.localeCompare(a.key));
    return ok(out);
  }
  if (method === 'GET' && path === '/photos/folders') {
    const by = new Map<string, PhotoDetail[]>();
    for (const p of photos) by.set(p.folder, [...(by.get(p.folder) ?? []), p]);
    const out: PhotoFolder[] = [...by].map(([folder, ps]) => ({ path: `photos/${folder}`, name: folder.split('/').pop()!, count: ps.length, latest: ps[0].takenAt, coverId: ps[0].id, cover: ps[0].thumb }));
    return ok(out);
  }
  if (method === 'GET' && path === '/photos') {
    const month = q.get('month');
    const folder = q.get('folder');
    let list = photos.filter((p) => (!month || p.takenAt.startsWith(month)) && (!folder || `photos/${p.folder}` === folder || `photos/${p.folder}`.startsWith(`${folder}/`)));
    if (q.get('sort') === 'oldest') list = list.slice().reverse();
    return ok(page(list.map(photoCard), q));
  }
  if (method === 'GET' && (m = /^\/photos\/([^/]+)$/.exec(path))) {
    const p = photos.find((x) => x.id === m![1]);
    return p ? ok(p) : nf('Photo');
  }

  if (method === 'GET' && path === '/books/continue') {
    return ok(books.map(withProgress).filter((b) => b.resume && !b.resume.finished).sort((a, b) => b.resume!.updatedAt.localeCompare(a.resume!.updatedAt)).map(bookCard));
  }
  if (method === 'GET' && path === '/books/series') {
    const by = new Map<string, MBook[]>();
    for (const b of books) if (b.series) by.set(b.series, [...(by.get(b.series) ?? []), b]);
    const out: SeriesCard[] = [...by].map(([name, bs]) => ({ name, count: bs.length, author: bs[0].author, art: bs[0].art }));
    return ok(out);
  }
  if (method === 'GET' && path === '/books') {
    const s = text(q.get('q'));
    const kind = q.get('kind');
    const filter = q.get('filter');
    const sort = q.get('sort') ?? 'title';
    let list = books.map(withProgress).filter((b) => (!kind || b.kind === kind) && (!s || b.title.toLowerCase().includes(s) || (b.author ?? '').toLowerCase().includes(s)));
    if (filter === 'reading') list = list.filter((b) => b.resume && !b.resume.finished);
    if (filter === 'unread') list = list.filter((b) => !b.resume);
    if (filter === 'finished') list = list.filter((b) => b.finished);
    list.sort((a, b) =>
      sort === 'author' ? (a.author ?? '').localeCompare(b.author ?? '') : sort === 'series' ? (a.series ?? '~').localeCompare(b.series ?? '~') || (a.seriesIndex ?? 0) - (b.seriesIndex ?? 0)
      : sort === 'recent' ? (b.resume?.updatedAt ?? '').localeCompare(a.resume?.updatedAt ?? '') : a.title.localeCompare(b.title));
    return ok(page(list.map(bookCard), q));
  }
  if (method === 'GET' && (m = /^\/books\/([^/]+)\/file$/.exec(path))) {
    const b = books.find((x) => x.id === m![1]);
    if (!b) return nf('Book');
    if (b.format === 'epub') return new Response(epubFor(b) as BlobPart, { status: 200, headers: { 'Content-Type': 'application/epub+zip' } });
    return nf('File');
  }
  if (method === 'GET' && (m = /^\/books\/([^/]+)$/.exec(path))) {
    const b = books.find((x) => x.id === m![1]);
    return b ? ok(withProgress(b)) : nf('Book');
  }
  if (method === 'PUT' && (m = /^\/books\/([^/]+)\/progress$/.exec(path))) {
    const b = (body ?? {}) as { position?: string; percent?: number; finished?: boolean };
    progress.set(m[1], { position: b.position ?? '', percent: b.percent ?? 0, finished: b.finished ?? (b.percent ?? 0) >= 0.985, updatedAt: new Date().toISOString() });
    return { status: 204 };
  }
  if (method === 'DELETE' && (m = /^\/books\/([^/]+)\/progress$/.exec(path))) {
    progress.delete(m[1]);
    return { status: 204 };
  }
  return null;
}


// ---- music playlists (mock) ----
type MockPl = { id: string; name: string; description: string | null; items: { itemId: string; trackId: string }[]; updatedAt: string };
const mockPls: MockPl[] = [];
let mockPlSeq = 1;
export function handleMusicPlaylists(method: string, path: string, body: unknown, tracks: Map<string, Record<string, unknown>>): Response | null {
  const js = (b: unknown, status = 200) => new Response(JSON.stringify(b), { status, headers: { 'Content-Type': 'application/json' } });
  const card = (p: MockPl) => {
    const ts = p.items.map((i) => tracks.get(i.trackId)).filter(Boolean) as Record<string, unknown>[];
    return { id: p.id, name: p.name, description: p.description, trackCount: ts.length, durationMs: ts.reduce((n, t) => n + Number(t.durationMs ?? 0), 0), covers: [], updatedAt: p.updatedAt };
  };
  const detail = (p: MockPl) => ({
    ...card(p),
    items: p.items.flatMap((i) => {
      const t = tracks.get(i.trackId);
      if (!t) return [];
      const { dur: _d, ...rest } = t;
      return [{ ...rest, itemId: i.itemId }];
    }),
  });
  if (path === '/music/playlists' && method === 'GET') return js({ items: mockPls.map(card) });
  if (path === '/music/playlists' && method === 'POST') {
    const b = body as { name: string; trackIds?: string[] };
    const p: MockPl = { id: `mp${mockPlSeq++}`, name: b.name, description: null, items: (b.trackIds ?? []).map((t) => ({ itemId: `i${mockPlSeq++}`, trackId: t })), updatedAt: new Date().toISOString() };
    mockPls.unshift(p);
    return js(detail(p));
  }
  const m = /^\/music\/playlists\/([^/]+)(?:\/(tracks|order)(?:\/([^/]+))?)?$/.exec(path);
  if (!m) return null;
  const p = mockPls.find((x) => x.id === m[1]);
  if (!p) return js({ error: { code: 'not_found', message: 'no such playlist' } }, 404);
  p.updatedAt = new Date().toISOString();
  if (!m[2] && method === 'GET') return js(detail(p));
  if (!m[2] && method === 'PATCH') { const b = body as { name?: string }; if (b.name) p.name = b.name; return js(detail(p)); }
  if (!m[2] && method === 'DELETE') { mockPls.splice(mockPls.indexOf(p), 1); return new Response(null, { status: 204 }); }
  if (m[2] === 'tracks' && method === 'POST') { for (const t of (body as { trackIds: string[] }).trackIds) p.items.push({ itemId: `i${mockPlSeq++}`, trackId: t }); return js(detail(p)); }
  if (m[2] === 'tracks' && method === 'DELETE') { p.items = p.items.filter((i) => i.itemId !== m[3]); return new Response(null, { status: 204 }); }
  if (m[2] === 'order' && method === 'PUT') { const order = (body as { itemIds: string[] }).itemIds; p.items = order.map((id) => p.items.find((i) => i.itemId === id)!).filter(Boolean); return js(detail(p)); }
  return null;
}
export const mockPlaylistTracks = (id: string): string[] => mockPls.find((p) => p.id === id)?.items.map((i) => i.trackId) ?? [];
