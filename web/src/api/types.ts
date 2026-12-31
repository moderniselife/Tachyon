// Types mirror docs/api.md (Tachyon client API v1).

export type Kind = 'movie' | 'show' | 'season' | 'episode';
export type Badge = 'binge-ready' | 'new-episode' | 'new-series' | 'returning' | 'ended' | null;

export interface Art {
  poster: string | null;
  backdrop: string | null;
  thumb: string | null;
  bg: string;
  ink: string;
  /** Where to keep in view when the backdrop is cropped (0..1 from the left/top); absent: centre. */
  backdropFocus?: { x: number; y: number };
}

export interface TitleCard {
  id: string;
  kind: Kind;
  title: string;
  year: number | null;
  badge: Badge;
  art: Art;
  meta: string;
  progress: number | null;
  playable: boolean;
  /** Season number, on season cards. */
  number?: number;
}

export interface EpisodeCard extends TitleCard {
  showId: string;
  showTitle: string;
  seasonNumber: number | null;
  episodeNumber: number | null;
  absoluteNumber: number | null;
  code: string;
  durationMs: number | null;
  positionMs: number | null;
  watched: boolean;
  ready: boolean;
  overview: string | null;
  /** The overview with its formatting, when it has any (newer servers). */
  overviewRich?: RichBlock[];
  /** TMDB's audience score for the episode, out of 10. */
  rating?: number | null;
  credits?: EpisodeCredits | null;
  /** Set on a session's `next` card when the server moved on differently (an episode skipped, a new season). */
  note?: string | null;
}

export interface EpisodeCredits {
  directors: string[];
  writers: string[];
  guestStars: { name: string; character: string }[];
}

export interface Hero extends TitleCard {
  overview: string | null;
  label: string;
  next: EpisodeCard | null;
  /** Clear logo shown in place of the title text, when the title has one. */
  logo?: string;
}

export interface Row {
  id: string;
  title: string;
  style: 'landscape' | 'poster';
  items: (TitleCard | EpisodeCard)[];
}

export interface HomeData {
  hero: Hero | null;
  rows: Row[];
  /** Top 10 and Popular on the streaming services (api/charts.ts Chart). */
  charts?: import('./charts').Chart[];
  /** Row id → its line, category, card labels and a title to request (api/categories.ts). */
  about?: Record<string, import('./categories').RowAbout>;
  /** "In the mood for something…" tiles, after the row they name. */
  moods?: import('./categories').Moods;
  /** "Watch in one weekend", shown big after the mood tiles. */
  band?: import('./categories').Band;
}

export type LibraryKind = 'movies' | 'shows' | 'anime' | 'music' | 'photos' | 'books' | 'courses' | 'live';

export interface Library {
  id: string;
  name: string;
  kind: LibraryKind;
  count: number;
  countLabel: string;
}

/** A run of description text with one style; "\n" is a line break. */
export interface RichSpan {
  text: string;
  bold?: boolean;
  italic?: boolean;
  /** An http(s) address (checked again before it is opened). */
  href?: string;
}

/** A description's structure, from the server (never HTML). */
export type RichBlock =
  | { type: 'paragraph'; spans: RichSpan[] }
  | { type: 'heading'; level: number; spans: RichSpan[] }
  | { type: 'quote'; spans: RichSpan[] }
  | { type: 'list'; ordered: boolean; start: number; items: RichSpan[][] };

export interface TitleDetail extends TitleCard {
  overview: string | null;
  overviewRich?: RichBlock[];
  genres: string[];
  runtimeMs: number | null;
  firstAired: string | null;
  lastAired: string | null;
  seasonCount: number | null;
  episodeCount: number | null;
  readyCount: number | null;
  /** Watched by this profile: a film or episode played, a show or season with every episode. */
  watched?: boolean;
  tags: string[];
  next: EpisodeCard | null;
  seasons: TitleCard[];
  inWatchlist?: boolean;
  favorite?: boolean;
  /** This profile's rating, 1..10. */
  userRating?: number | null;
  /** Community rating, 0..10. */
  rating?: number | null;
  /** Every available copy of a movie or episode, best first. */
  versions?: Version[];
  /** Remote copies hidden because a local copy exists (`hidden: true`); absent when there are none. */
  moreVersions?: Version[];
  /** Billed cast, linked to people pages. */
  cast?: Credit[];
  /** Directors, writers and creators. */
  crew?: Credit[];
  keywords?: string[];
  /** YouTube trailers and teasers, best first. */
  trailers?: Trailer[];
  /** IMDb, Rotten Tomatoes and Metacritic (when the server has an OMDb key). */
  ratings?: ExternalRatings;
  /** The collection this film is part of. */
  collection?: { id: string; name: string };
  /** Recommended and similar titles that are in the library. */
  moreLikeThis?: TitleCard[];
  logo?: string;
  clearArt?: string;
  banner?: string;
  certifications?: Record<string, string>;
  originalTitle?: string;
  localizedTitle?: string;
  /** Tagline, status, networks and the like (all optional or empty when unknown). */
  facts?: TitleFacts;
}

/** The "About" details of a title, from TMDB. Languages and countries are ISO codes. */
export interface TitleFacts {
  tagline?: string | null;
  status?: string | null;
  networks?: string[];
  studios?: string[];
  originalLanguage?: string | null;
  spokenLanguages?: string[];
  countries?: string[];
  imdbId?: string | null;
  tmdbId?: number | null;
}

export interface Credit {
  /** Null for credits not linked to a person page yet. */
  personId: string | null;
  name: string;
  photo: string | null;
  /** Role played (cast). */
  character: string | null;
  /** Director, Writer, Creator... (crew). */
  job: string | null;
}

export interface Trailer {
  /** YouTube video id. */
  key: string;
  name: string;
  type: string;
}

export interface ExternalRatings {
  /** TMDB's audience score out of 10. */
  tmdb?: number | null;
  imdb?: number | null;
  imdbVotes?: number | null;
  rottenTomatoes?: number | null;
  metacritic?: number | null;
}

export interface FilmographyItem {
  tmdbId: number | null;
  kind: 'movie' | 'show';
  title: string;
  year: number | null;
  poster: string | null;
  department: 'cast' | 'crew';
  character: string | null;
  job: string | null;
  /** Set for titles in the library. */
  titleId: string | null;
  card?: TitleCard | null;
}

export interface PersonDetail {
  id: string;
  tmdbId: number;
  name: string;
  photo: string | null;
  biography: string | null;
  biographyRich?: RichBlock[];
  birthday: string | null;
  deathday: string | null;
  placeOfBirth: string | null;
  knownForDepartment: string | null;
  knownFor: { tmdbId: number; kind: 'movie' | 'show'; title: string; year: number | null; poster: string | null; titleId: string | null }[];
  filmography: { inLibrary: FilmographyItem[]; notInLibrary: FilmographyItem[] };
}

export interface MissingFilm {
  tmdbId: number;
  title: string;
  year: number | null;
  releaseDate: string | null;
  poster: string | null;
  overview: string | null;
}

/** One playable copy (file) of a title. */
export interface Version {
  /** Pass as `fileId` to POST /titles/{id}/play. */
  fileId: string;
  /** "4K HDR10 · Remux · Atmos", edition first when there is one. */
  label: string;
  edition: string | null;
  /** remux, bluray, webdl, webrip, hdtv, dvd, cam ... */
  source: string | null;
  /** Name of the source (storage) holding the file. */
  storage: string;
  size: number;
  score: number;
  resolution: number | null;
  hdr: string | null;
  videoCodec: string | null;
  audioChannels: number | null;
  atmos: boolean;
  bitrateKbps: number | null;
  /** What plays by default. */
  preferred: boolean;
  /** A remote copy hidden behind a local one (only in `moreVersions`). Play it by `fileId` anyway. */
  hidden?: boolean;
  /** Why it is hidden: `copied-locally`. */
  reason?: string | null;
  /** This is the local copy that hides a remote one. */
  copiedLocally?: boolean;
  /** The copy is on a friend's Plex server; its name. */
  friendServer?: string;
}

export interface PlayTrack {
  index: number;
  type: 'video' | 'audio' | 'subtitle';
  codec: string;
  language: string | null;
  title: string | null;
  default: boolean;
  /** A track the server made: "ai-dub" is an AI dub (an audio rendition of the HLS stream). */
  generated?: 'ai-dub';
  state?: 'pending' | 'ready';
}

/** What this client can play (the body of POST /titles/{id}/play). */
export interface ClientProfile {
  containers: string[];
  videoCodecs: string[];
  audioCodecs: string[];
  maxHeight?: number;
  maxBitrateKbps?: number;
  hdr: boolean;
  subtitles: string[];
  hls: boolean;
  /** 10-bit, 4:2:2 and 4:4:4 H.264 must be converted: this device decodes H.264 in hardware only. */
  hardwareH264Only?: boolean;
  /** 2 = "play me stereo": the server mixes surround down itself with the voices at full level (a player's own downmix makes them about 8 dB quieter). Absent keeps surround as it is. */
  maxAudioChannels?: number;
}

export type QualityLevel = 'original' | 'high' | 'medium' | 'low';
export type QualitySetting = 'auto' | QualityLevel;

/** The quality a session plays at (absent from older servers and from files sent as they are). */
export interface PlayQuality {
  setting: string;
  level: QualityLevel;
  /** The server lowered it by advice (the player followed it). */
  automatic: boolean;
  reason?: string;
  /** A plain sentence to show when `automatic`. */
  message?: string;
  options: { id: string; label: string }[];
}

/** The answer to POST /sessions/{id}/quality. */
export interface QualityAdvice {
  action: 'none' | 'lower' | 'raise';
  level?: QualityLevel;
  cause?: 'connection' | 'server' | 'storage';
  message?: string;
}

/** The body of POST /sessions/{id}/quality. */
export interface QualityReport {
  stalls: number;
  bufferingMs: number;
  bandwidthKbps?: number;
  bufferAheadMs?: number;
}

export interface PlayRequest {
  /** Picture quality: Auto plays the original and lets the server advise a step down. */
  quality?: QualitySetting;
  /** Set when following the server's advice to step down. */
  qualityReason?: string;
  profile?: ClientProfile;
  audioIndex?: number;
  subtitleIndex?: number;
  startMs?: number;
  /** Play this version (a `Version.fileId`) instead of the best one. */
  fileId?: string;
}

export type PlayMethod = 'direct' | 'remux' | 'transcode';

/** A text subtitle the server serves as WebVTT. */
export interface PlaySubtitle {
  index: number;
  language: string | null;
  title: string | null;
  codec: string;
  url: string;
  external: boolean;
  forced: boolean;
  default: boolean;
  /** Made by the server's configured LLM / speech-to-text rather than read from a file. */
  generated?: 'ai-transcription' | 'ai-translation';
  /** For generated tracks: `pending` (made when first loaded) or `ready` (cached). */
  state?: 'pending' | 'ready';
}

export interface PlaySession {
  id: string;
  title: EpisodeCard | TitleCard;
  url: string;
  mime: string;
  container: 'mkv' | 'mp4' | 'other';
  startMs: number;
  durationMs: number | null;
  ready: boolean;
  tracks: PlayTrack[];
  video: { codec: string; width: number | null; height: number | null; bitrateKbps: number | null } | null;
  sourceLabel: string;
  /** The file being played (one of `versions`). */
  fileId?: string;
  /** All versions of the title when there is more than one. */
  versions?: Version[];
  next: EpisodeCard | null;
  method: PlayMethod;
  hlsUrl: string | null;         // HLS master playlist when method is remux or transcode (same as url)
  reasons: string[];             // why the file is not played directly
  note?: string;                 // the same in one plain sentence, shown as the video starts
  subtitles: PlaySubtitle[];     // text subtitles as WebVTT; image subtitles are only in tracks (burn-in)
  markers?: Markers;             // intro and credits, when detected
  trickplay?: TrickplayManifest; // scrub previews, when generated
  chapters?: Chapter[];          // chapters of the file, in order
  quality?: PlayQuality;
  loudness?: Loudness;           // measured loudness and the levelling gain
}

export interface Markers {
  introStartMs?: number;
  introEndMs?: number;
  creditsStartMs?: number;
}

export interface TrickplayManifest {
  intervalMs: number;
  tileWidth: number;
  tileHeight: number;
  columns: number;
  rows: number;
  thumbCount: number;
  sheetCount: number;
  /** `{n}` stands for the sheet index. */
  sheetUrl: string;
}

export interface CollectionSummary {
  id: string;
  name: string;
  description: string | null;
  kind: 'smart' | 'manual' | 'tmdb';
  pinned: boolean;
  count: number;
  art: Art[];
  /** TMDB collections: films the library does not have. */
  missing?: MissingFilm[];
}

export interface PlaylistSummary {
  id: string;
  name: string;
  description: string | null;
  count: number;
  durationMs: number;
  art: Art[];
}

export interface PlaylistItem {
  itemId: string;
  title: TitleCard | EpisodeCard;
}

export interface PlaylistDetail extends PlaylistSummary {
  items: PlaylistItem[];
}

export interface PlayQueue {
  id: string;
  index: number;
  count: number;
  shuffle: boolean;
  items: (TitleCard | EpisodeCard)[];
}

export interface QueueStep {
  index: number;
  count: number;
  item: TitleCard | EpisodeCard | null;
}

export interface Marks {
  watchlist: string[];
  favorites: string[];
  ratings: Record<string, number>;
}

export interface ServerStatus {
  version: string;
  indexedBytes: number | null;
  totalBytes: number;
  indexedFiles?: number | null;
  totalFiles?: number | null;
  sources: { name: string; online: boolean; latencyMs: number | null }[];
  medianStartMs: number | null;
}

export interface Page<T> {
  items: T[];
  nextCursor: string | null;
}

// The contract names `user` and `profiles` in the login response without defining them.
export interface User {
  id: string;
  name: string;
  /** Admin accounts get the admin panel. */
  admin?: boolean;
}
export interface Profile {
  id: string;
  name: string;
  color?: string | null;
  /** An emoji shown instead of the first letter of the name, when the profile picked one. */
  icon?: string | null;
  /** Switching to it needs its PIN. */
  hasPin?: boolean;
  /** Content-rating limit, e.g. "PG". */
  maxRating?: string | null;
  /** The account's apps open in this profile without asking who's watching. */
  isDefault?: boolean;
}
export interface LoginResponse {
  token: string;
  user: User;
  profiles: Profile[];
}

export type LibraryFilter = 'all' | 'unwatched' | 'in-progress' | 'binge-ready' | 'returning';
export type LibrarySort = 'added' | 'title' | 'year' | 'released' | 'rating' | 'watched';

export function isEpisode(t: TitleCard): t is EpisodeCard {
  return t.kind === 'episode' && 'showId' in t;
}

// ---- music, photos, books (docs/api.md, "Music, photos and books") ---------------------------------

export interface ArtistCard {
  id: string;
  name: string;
  albumCount: number;
  trackCount: number;
  art: Art;
  meta: string;
}

export interface AlbumCard {
  id: string;
  title: string;
  artist: string;
  artistId: string;
  year: number | null;
  genre: string | null;
  compilation: boolean;
  trackCount: number;
  durationMs: number;
  art: Art;
  meta: string;
}

export interface ReplayGain {
  trackGain: number | null;
  trackPeak: number | null;
  albumGain: number | null;
  albumPeak: number | null;
}

export interface Gapless {
  encoderDelay: number | null;
  encoderPadding: number | null;
  sampleRate: number | null;
}

export interface TrackDto {
  id: string;
  title: string;
  artist: string;
  albumArtist: string;
  artistId: string;
  album: string;
  albumId: string;
  disc: number;
  track: number | null;
  durationMs: number | null;
  codec: string | null;
  bitrateKbps: number | null;
  sampleRate: number | null;
  channels: number | null;
  bitDepth: number | null;
  year: number | null;
  genre: string | null;
  art: string | null;
}

export interface QueueItem extends TrackDto {
  url: string;
  mime: string;
  method: 'direct' | 'transcode';
  continuesToNext: boolean;
  replayGain: ReplayGain | null;
  gapless: Gapless | null;
}

export interface LyricLine {
  ms: number;
  text: string;
}

export interface Lyrics {
  synced: LyricLine[] | null;
  plain: string | null;
  source: 'embedded' | 'sidecar' | 'lrclib' | null;
  instrumental: boolean;
}

export interface MusicQueue {
  items: QueueItem[];
  index: number;
}

export interface QueueRequest {
  albumId?: string;
  playlistId?: string;
  artistId?: string;
  trackIds?: string[];
  libraryId?: string;
  shuffle?: boolean;
  startTrackId?: string;
  limit?: number;
  profile?: { audioCodecs: string[]; maxBitrateKbps?: number };
}

export interface ArtistDetail extends ArtistCard {
  albums: AlbumCard[];
}

export interface AlbumDetail extends AlbumCard {
  discs: number;
  tracks: TrackDto[];
}

export interface MusicSearch {
  artists: ArtistCard[];
  albums: AlbumCard[];
  tracks: TrackDto[];
}

export interface PhotoCard {
  id: string;
  takenAt: string;
  takenExif: boolean;
  width: number | null;
  height: number | null;
  folder: string;
  name: string;
  thumb: string;
}

export interface PhotoDetail extends PhotoCard {
  path: string;
  sizeBytes: number;
  cameraMake: string | null;
  cameraModel: string | null;
  lens: string | null;
  iso: number | null;
  fNumber: number | null;
  exposure: string | null;
  focalLength: number | null;
  gps: { latitude: number; longitude: number; altitude: number | null } | null;
  orientation: number;
  exif: Record<string, unknown>;
  original: string;
  large: string;
}

export interface PhotoBucket {
  key: string;
  count: number;
}

export interface PhotoFolder {
  path: string;
  name: string;
  count: number;
  latest: string;
  coverId: string;
  cover: string;
}

export type BookKind = 'ebook' | 'comic' | 'audiobook';

export interface BookCard {
  id: string;
  kind: BookKind;
  title: string;
  author: string | null;
  series: string | null;
  seriesIndex: number | null;
  format: string;
  year: number | null;
  pages: number | null;
  durationMs: number | null;
  art: Art;
  meta: string;
  progress: number | null;
  finished: boolean;
}

export interface ChapterDto {
  index: number;
  title: string;
  startMs: number;
  endMs: number | null;
}

export interface PartDto {
  index: number;
  title: string | null;
  durationMs: number | null;
  startMs: number;
  url: string;
  mime: string;
}

export interface BookProgress {
  position: string;
  percent: number;
  finished: boolean;
  updatedAt: string;
}

export interface BookDetail extends BookCard {
  description: string | null;
  descriptionRich?: RichBlock[];
  publisher: string | null;
  language: string | null;
  isbn: string | null;
  fileUrl: string | null;
  mime: string;
  pagesUrl: string | null;
  chapters: ChapterDto[];
  parts: PartDto[];
  /** The profile's saved position (the card's `progress` is the 0..1 fraction). */
  resume: BookProgress | null;
}

export interface SeriesCard {
  name: string;
  count: number;
  author: string | null;
  art: Art;
}

export interface MusicPlaylistCard {
  id: string;
  name: string;
  description: string | null;
  trackCount: number;
  durationMs: number;
  covers: string[];
  updatedAt: string;
}

export interface MusicPlaylistItem extends TrackDto {
  itemId: string;
}

export interface MusicPlaylistDetail extends MusicPlaylistCard {
  items: MusicPlaylistItem[];
  /** Set when the playlist was imported from another service. */
  importId?: string;
  /** Imported songs still to arrive; they join the playlist by themselves. */
  waiting?: number;
}

export interface Chapter {
  startMs: number;
  endMs: number;
  title: string | null;
}

export interface Loudness {
  integratedLufs: number;
  truePeakDb: number;
  gainDb: number;
}
