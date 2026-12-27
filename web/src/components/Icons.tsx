import type { SVGProps } from 'react';

type P = SVGProps<SVGSVGElement> & { size?: number };

function Svg({ size = 22, children, ...rest }: P) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={2} strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" focusable="false" {...rest}>
      {children}
    </svg>
  );
}

export const IconSearch = (p: P) => <Svg {...p}><circle cx="11" cy="11" r="7" /><path d="M21 21l-4.5-4.5" /></Svg>;
export const IconDownload = (p: P) => <Svg {...p}><path d="M12 4v11M7.5 11l4.5 4.5 4.5-4.5M5 20h14" /></Svg>;
export const IconBack = (p: P) => <Svg {...p}><path d="M15 5l-7 7 7 7" /></Svg>;
export const IconPlus = (p: P) => <Svg {...p}><path d="M12 5v14M5 12h14" /></Svg>;
export const IconCheck = (p: P) => <Svg {...p}><path d="M5 12.5l4.5 4.5L19 7.5" /></Svg>;
export const IconClose = (p: P) => <Svg {...p}><path d="M6 6l12 12M18 6L6 18" /></Svg>;
export const IconChevronDown = (p: P) => <Svg {...p}><path d="M6 9l6 6 6-6" /></Svg>;
export const IconPin = ({ filled, ...p }: P & { filled?: boolean }) => <Svg {...p} fill={filled ? 'currentColor' : 'none'}><path d="M9 4h6l-1 6 3 3v2H7v-2l3-3zM12 15v5" /></Svg>;
export const IconLibraries = (p: P) => <Svg {...p}><rect x="4" y="4" width="4" height="16" rx="1" /><rect x="10" y="4" width="4" height="16" rx="1" /><path d="M16.5 5.5l3.2 1-3.7 13.5-3.2-1z" /></Svg>;
export const IconHome = (p: P) => <Svg {...p}><path d="M4 11l8-7 8 7v8a1 1 0 01-1 1h-4v-6H9v6H5a1 1 0 01-1-1z" /></Svg>;
export const IconTv = (p: P) => <Svg {...p}><rect x="3" y="5" width="18" height="12" rx="2" /><path d="M8 21h8M12 17v4" /></Svg>;
export const IconFilm = (p: P) => <Svg {...p}><rect x="4" y="4" width="16" height="16" rx="2" /><path d="M8 4v16M16 4v16M4 9h4M4 15h4M16 9h4M16 15h4" /></Svg>;
export const IconRadio = (p: P) => <Svg {...p}><circle cx="12" cy="12" r="2" /><path d="M7.8 7.8a6 6 0 000 8.4M16.2 7.8a6 6 0 010 8.4M4.9 4.9a10 10 0 000 14.2M19.1 4.9a10 10 0 010 14.2" /></Svg>;
export const IconGrid = (p: P) => <Svg {...p}><rect x="4" y="4" width="7" height="7" rx="1.5" /><rect x="13" y="4" width="7" height="7" rx="1.5" /><rect x="4" y="13" width="7" height="7" rx="1.5" /><rect x="13" y="13" width="7" height="7" rx="1.5" /></Svg>;
export const IconSettings = (p: P) => <Svg {...p}><circle cx="12" cy="12" r="3" /><path d="M19.4 15a1.7 1.7 0 00.3 1.9l.1.1a2 2 0 11-2.8 2.8l-.1-.1a1.7 1.7 0 00-1.9-.3 1.7 1.7 0 00-1 1.5V21a2 2 0 11-4 0v-.1a1.7 1.7 0 00-1.1-1.5 1.7 1.7 0 00-1.9.3l-.1.1a2 2 0 11-2.8-2.8l.1-.1a1.7 1.7 0 00.3-1.9 1.7 1.7 0 00-1.5-1H3a2 2 0 110-4h.1a1.7 1.7 0 001.5-1.1 1.7 1.7 0 00-.3-1.9l-.1-.1a2 2 0 112.8-2.8l.1.1a1.7 1.7 0 001.9.3h0a1.7 1.7 0 001-1.5V3a2 2 0 114 0v.1a1.7 1.7 0 001 1.5 1.7 1.7 0 001.9-.3l.1-.1a2 2 0 112.8 2.8l-.1.1a1.7 1.7 0 00-.3 1.9v0a1.7 1.7 0 001.5 1H21a2 2 0 110 4h-.1a1.7 1.7 0 00-1.5 1z" /></Svg>;

export function IconPlay({ size = 22, ...rest }: P) {
  return <svg width={size} height={size} viewBox="0 0 22 22" aria-hidden="true" focusable="false" {...rest}><path d="M5 3l14 8-14 8z" fill="currentColor" /></svg>;
}
export function IconPause({ size = 26, ...rest }: P) {
  return <svg width={size} height={size} viewBox="0 0 26 26" aria-hidden="true" focusable="false" {...rest}><rect x="6" y="4" width="5" height="18" rx="1" fill="currentColor" /><rect x="15" y="4" width="5" height="18" rx="1" fill="currentColor" /></svg>;
}
export function IconBolt({ size = 18, ...rest }: P) {
  return <svg width={size} height={size} viewBox="0 0 18 18" aria-hidden="true" focusable="false" {...rest}><path d="M10 1L3 10h5l-1 7 7-9H9z" fill="currentColor" /></svg>;
}
export const IconSeekBack = (p: P) => (
  <Svg {...p}>
    <path d="M3.5 12a8.5 8.5 0 108.5-8.5H8" />
    <path d="M11 .8L7.8 3.5 11 6.2" />
    <text x="12" y="15.6" textAnchor="middle" fontSize="7.4" fontWeight="700" fontFamily="Inter, sans-serif" fill="currentColor" stroke="none">10</text>
  </Svg>
);
export const IconSeekFwd = (p: P) => (
  <Svg {...p}>
    <path d="M20.5 12A8.5 8.5 0 1112 3.5h4" />
    <path d="M13 .8l3.2 2.7L13 6.2" />
    <text x="12" y="15.6" textAnchor="middle" fontSize="7.4" fontWeight="700" fontFamily="Inter, sans-serif" fill="currentColor" stroke="none">10</text>
  </Svg>
);
export const IconVolume = (p: P) => <Svg {...p}><path d="M4 9.5v5h4l5 4v-13l-5 4z" /><path d="M16.5 9a4 4 0 010 6M19 6.5a8 8 0 010 11" /></Svg>;
export const IconMute = (p: P) => <Svg {...p}><path d="M4 9.5v5h4l5 4v-13l-5 4z" /><path d="M17 9.5l4 5M21 9.5l-4 5" /></Svg>;
export const IconAudio = (p: P) => <Svg {...p}><path d="M4 14v-2a8 8 0 0116 0v2" /><rect x="3" y="14" width="4" height="6" rx="1.5" /><rect x="17" y="14" width="4" height="6" rx="1.5" /></Svg>;
export const IconSubtitles = (p: P) => <Svg {...p}><rect x="3" y="5" width="18" height="14" rx="2.5" /><path d="M7 11h3M13 11h4M7 15h5M15 15h2" /></Svg>;
export const IconFullscreen = (p: P) => <Svg {...p}><path d="M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5" /></Svg>;
export const IconInfo = (p: P) => <Svg {...p}><circle cx="12" cy="12" r="9" /><path d="M12 11v6M12 7.5v.5" /></Svg>;
export const IconStats = (p: P) => <Svg {...p}><path d="M5 20V11M12 20V5M19 20v-6" /></Svg>;
export const IconMore = (p: P) => <Svg {...p}><circle cx="5" cy="12" r="1.6" /><circle cx="12" cy="12" r="1.6" /><circle cx="19" cy="12" r="1.6" /></Svg>;
export const IconShuffle = (p: P) => <Svg {...p}><path d="M3 7h3.5c3 0 4 2 5.5 5s2.5 5 5.5 5H21M3 17h3.5c1.4 0 2.3-.4 3-1M14 8c.8-.6 1.8-1 3.500-1H21" /><path d="M18 4l3 3-3 3M18 14l3 3-3 3" /></Svg>;
export const IconHeart = (p: P) => <Svg {...p}><path d="M12 20s-7-4.4-7-10a4 4 0 017-2.6A4 4 0 0119 10c0 5.600-7 10-7 10z" /></Svg>;
export const IconThumbDown = (p: P) => <Svg {...p}><path d="M17 14V4M17 4h2.5A1.5 1.5 0 0121 5.5v7a1.5 1.5 0 01-1.5 1.5H17M17 4H8.6a2 2 0 00-2 1.6l-1.3 7A2 2 0 007.3 15H11l-.8 3.6A1.7 1.7 0 0011.9 20.6L17 14" /></Svg>;
export const IconStar = (p: P) => <Svg {...p}><path d="M12 4l2.4 5 5.600.7-4.100 3.900 1 5.500L12 16.400 7.100 19.100l1-5.500L4 9.700 9.600 9z" /></Svg>;
export const IconList = (p: P) => <Svg {...p}><path d="M8 6h12M8 12h12M8 18h12M4 6h.01M4 12h.01M4 18h.01" /></Svg>;
export const IconUser = (p: P) => <Svg {...p}><circle cx="12" cy="8" r="4" /><path d="M4 20c1-4 4-6 8-6s7 2 8 6" /></Svg>;

export function Logo({ size = 34 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 34 34" aria-hidden="true" focusable="false">
      <circle cx="24" cy="17" r="7" fill="var(--accent)" />
      <path d="M2 17h14M6 11h10M6 23h10" stroke="var(--accent)" strokeWidth="2" strokeLinecap="round" />
    </svg>
  );
}

export const IconPrev = (p: P) => <Svg {...p}><path d="M6 5v14" /><path d="M19 5L9 12l10 7z" fill="currentColor" /></Svg>;
export const IconNext = (p: P) => <Svg {...p}><path d="M18 5v14" /><path d="M5 5l10 7-10 7z" fill="currentColor" /></Svg>;
export const IconRepeat = (p: P) => <Svg {...p}><path d="M17 2l4 4-4 4" /><path d="M3 11V9a3 3 0 013-3h15M7 22l-4-4 4-4" /><path d="M21 13v2a3 3 0 01-3 3H3" /></Svg>;
export const IconQueue = (p: P) => <Svg {...p}><path d="M4 6h12M4 12h12M4 18h8M19 14v6l4-3z" /></Svg>;
export const IconLyrics = (p: P) => <Svg {...p}><path d="M4 5h11M4 10h11M4 15h6" /><path d="M18 19V8l3-1" /><circle cx="16" cy="19" r="2" /></Svg>;
export const IconMusic = (p: P) => <Svg {...p}><path d="M9 18V5l11-2v13" /><circle cx="6.5" cy="18" r="2.5" /><circle cx="17.5" cy="16" r="2.5" /></Svg>;
export const IconImage = (p: P) => <Svg {...p}><rect x="3" y="4" width="18" height="16" rx="2" /><circle cx="9" cy="10" r="1.8" /><path d="M21 16l-5-5-8 9" /></Svg>;
export const IconBook = (p: P) => <Svg {...p}><path d="M4 5a2 2 0 012-2h13v16H6a2 2 0 00-2 2z" /><path d="M4 21V5M8 7h7" /></Svg>;
export const IconCourse = (p: P) => <Svg {...p}><path d="M2 9l10-5 10 5-10 5z" /><path d="M6 11.2V16c0 1.4 2.7 3 6 3s6-1.6 6-3v-4.8M22 9v6" /></Svg>;
export const IconChevronRight = (p: P) => <Svg {...p}><path d="M9 6l6 6-6 6" /></Svg>;
export const IconChevronLeft = (p: P) => <Svg {...p}><path d="M15 6l-6 6 6 6" /></Svg>;
export const IconHeadphones = (p: P) => <Svg {...p}><path d="M4 15v-3a8 8 0 0116 0v3" /><rect x="3" y="14" width="4" height="7" rx="1.5" /><rect x="17" y="14" width="4" height="7" rx="1.5" /></Svg>;
export const IconTrash = (p: P) => <Svg {...p}><path d="M4 7h16M10 11v6M14 11v6M6 7l1 13h10l1-13M9 7V4h6v3" /></Svg>;
export const IconUp = (p: P) => <Svg {...p}><path d="M6 15l6-6 6 6" /></Svg>;
export const IconCast = (p: P) => <Svg {...p}><path d="M3 8V6a2 2 0 012-2h14a2 2 0 012 2v12a2 2 0 01-2 2h-5" /><path d="M3 12a8 8 0 018 8M3 16a4 4 0 014 4M3 20h.01" /></Svg>;
export const IconAirplay = (p: P) => <Svg {...p}><path d="M6 17H5a2 2 0 01-2-2V6a2 2 0 012-2h14a2 2 0 012 2v9a2 2 0 01-2 2h-1" /><path d="M12 15l5 6H7z" /></Svg>;
export const IconEdit = (p: P) => <Svg {...p}><path d="M4 20h4L19 9a2.8 2.8 0 00-4-4L4 16z" /><path d="M13.5 6.5l4 4" /></Svg>;
export const IconLock = (p: P) => <Svg {...p}><rect x="5" y="11" width="14" height="9" rx="2" /><path d="M8 11V8a4 4 0 018 0v3" /></Svg>;
export const IconUnlock = (p: P) => <Svg {...p}><rect x="5" y="11" width="14" height="9" rx="2" /><path d="M8 11V8a4 4 0 017.5-2" /></Svg>;
export const IconBell = (p: P) => <Svg {...p}><path d="M6 17V11a6 6 0 1112 0v6l1.5 2h-15zM10 21h4" /></Svg>;
export const IconMinimize = (p: P) => <Svg {...p}><rect x="3" y="4" width="18" height="16" rx="2" /><path d="M13 15h4v-4M17 15l-5-5" /></Svg>;
export const IconPip = (p: P) => <Svg {...p}><rect x="3" y="5" width="18" height="14" rx="2" /><rect x="12" y="12" width="7" height="5" rx="1" fill="currentColor" stroke="none" /></Svg>;
export const IconPeople = (p: P) => <Svg {...p}><circle cx="9" cy="8" r="3.2" /><path d="M3 19.5c.6-3.2 3-5 6-5s5.4 1.8 6 5" /><circle cx="17" cy="9" r="2.5" /><path d="M16.5 14.3c2.4.2 4 1.8 4.5 4.7" /></Svg>;
export const IconShare = (p: P) => <Svg {...p}><path d="M12 15V4M8 8l4-4 4 4" /><path d="M6 12H5a1 1 0 00-1 1v6a1 1 0 001 1h14a1 1 0 001-1v-6a1 1 0 00-1-1h-1" /></Svg>;
