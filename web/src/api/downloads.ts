import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api, mediaUrl } from './client';
import type { Art, ClientProfile } from './types';
import { clientProfile } from '../lib/capabilities';

export type DownloadQuality = 'original' | 'high' | 'medium' | 'low';
export type DownloadState = 'queued' | 'preparing' | 'ready' | 'failed';

export interface DownloadSubtitle {
  index: number;
  language: string | null;
  title: string | null;
  url: string;
}

/** One offline-download job (`GET /downloads`). */
export interface Download {
  id: string;
  titleId: string;
  kind: 'movie' | 'episode';
  title: string;
  subtitle: string | null;
  art: Art | null;
  year: number | null;
  quality: DownloadQuality;
  requestedQuality: DownloadQuality;
  state: DownloadState;
  /** 0 to 1. */
  progress: number;
  sizeBytes: number | null;
  estimatedBytes: number | null;
  durationMs: number | null;
  /** Where to fetch the file (the token rides on the query string); only when ready. */
  fileUrl: string | null;
  subtitles: DownloadSubtitle[];
  error: string | null;
  createdAt: string;
  readyAt: string | null;
  /** When the server may drop its copy (unfetched for 7 days); null for originals. */
  expiresAt: string | null;
  reasons: string[];
}

interface Rung {
  label: string;
  hint: string;
  /** Video + audio bitrate in kbit/s; null = the source file. */
  kbps: number | null;
}

/** The server's quality ladder (docs/api.md, "Offline downloads"). */
export const QUALITIES: Record<DownloadQuality, Rung> = {
  original: { label: 'Original', hint: 'The file as it is', kbps: null },
  high: { label: 'High', hint: '1080p, up to 8 Mbps', kbps: 8000 + 128 },
  medium: { label: 'Medium', hint: '720p, up to 4 Mbps', kbps: 4000 + 128 },
  low: { label: 'Low', hint: '480p, up to 1.5 Mbps', kbps: 1500 + 96 },
};

export const QUALITY_ORDER: DownloadQuality[] = ['original', 'high', 'medium', 'low'];

/** Estimated size of a download, in bytes, before the server has made it. */
export function estimateBytes(q: DownloadQuality, durationMs: number | null | undefined, originalBytes?: number | null): number | null {
  const rung = QUALITIES[q];
  if (rung.kbps === null) return originalBytes ?? null;
  if (!durationMs || durationMs <= 0) return null;
  return Math.round(((rung.kbps * 1000) / 8) * (durationMs / 1000) * 1.03);
}

export const isActive = (d: Pick<Download, 'state'>): boolean => d.state === 'queued' || d.state === 'preparing';

export function stateLabel(d: Pick<Download, 'state' | 'progress' | 'error'>): string {
  switch (d.state) {
    case 'queued': return 'Waiting in line';
    case 'preparing': return `Preparing ${Math.round(d.progress * 100)}%`;
    case 'ready': return 'Ready';
    case 'failed': return d.error ? `Failed: ${d.error}` : 'Failed';
  }
}

/** The job as a file the browser saves: its URL (with token) and a readable file name. */
export function saveTarget(d: Download): { href: string; filename: string } | null {
  if (d.state !== 'ready' || !d.fileUrl) return null;
  const base = [d.title, d.subtitle].filter(Boolean).join(' - ').replace(/[\\/:*?"<>|]+/g, '').replace(/\s+/g, ' ').trim() || `download-${d.id}`;
  const q = d.quality === 'original' ? '' : ` (${QUALITIES[d.quality].label})`;
  return { href: mediaUrl(d.fileUrl) ?? d.fileUrl, filename: `${base}${q}.mp4` };
}

/** Days until the server may drop its copy; null when it is kept (originals) or already past. */
export function daysLeft(d: Pick<Download, 'expiresAt'>, now = Date.now()): number | null {
  if (!d.expiresAt) return null;
  const ms = Date.parse(d.expiresAt) - now;
  return Number.isFinite(ms) ? Math.max(0, Math.ceil(ms / 86_400_000)) : null;
}

export const dkeys = { all: ['downloads'] as const };

export const useDownloads = () =>
  useQuery({
    queryKey: dkeys.all,
    queryFn: ({ signal }) => api.get<Download[]>('/downloads', undefined, signal),
    // keep polling while the server is still making something
    refetchInterval: (q) => (q.state.data?.some(isActive) ? 2500 : false),
  });

export interface NewDownload {
  titleId: string;
  quality: DownloadQuality;
  fileId?: string | null;
  profile?: ClientProfile;
}

export function useCreateDownload() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ titleId, quality, fileId, profile }: NewDownload) =>
      api.post<Download>(`/titles/${titleId}/downloads`, { quality, profile: profile ?? clientProfile(), ...(fileId ? { fileId } : {}) }),
    onSuccess: () => void qc.invalidateQueries({ queryKey: dkeys.all }),
  });
}

export function useDeleteDownload() {
  const qc = useQueryClient();
  return useMutation({ mutationFn: (id: string) => api.del(`/downloads/${id}`), onSuccess: () => void qc.invalidateQueries({ queryKey: dkeys.all }) });
}

// ---- admin ---------------------------------------------------------------------------------

export interface AdminDownload extends Download {
  profileId: string;
  profile: string;
  user: string;
}

export interface AdminDownloads {
  items: AdminDownload[];
  usedBytes: number;
  budgetBytes: number;
  transcodes: number;
  running: number;
  /** Live viewers hold every transcode slot, so conversions wait. */
  paused: boolean;
}

export const useAdminDownloads = () =>
  useQuery({ queryKey: ['admin', 'downloads'], queryFn: ({ signal }) => api.get<AdminDownloads>('/admin/downloads', undefined, signal), refetchInterval: 5000 });

export function useAdminDeleteDownload() {
  const qc = useQueryClient();
  return useMutation({ mutationFn: (id: string) => api.del(`/admin/downloads/${id}`), onSuccess: () => void qc.invalidateQueries({ queryKey: ['admin', 'downloads'] }) });
}
