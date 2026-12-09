import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from './client';

export interface AppNotification {
  id: string;
  kind: string;
  title: string;
  body: string;
  link: string | null;
  image: string | null;
  read: boolean;
  createdAt: string;
}

export interface NotificationPrefs {
  email: string;
  /** The server can send email (an admin set up SMTP). */
  emailAvailable: boolean;
  channels: { inApp: boolean; email: boolean };
  kinds: { kind: string; label: string; audience: string; enabled: boolean }[];
}

const key = ['notifications'] as const;

/** The unread count, refreshed every 30 seconds (cheap: one count query). */
export const useUnread = () =>
  useQuery({ queryKey: [...key, 'count'], queryFn: ({ signal }) => api.get<{ unread: number }>('/notifications/count', undefined, signal), refetchInterval: 30_000, staleTime: 15_000, retry: false });

export const useNotifications = (enabled: boolean) =>
  useQuery({ queryKey: [...key, 'list'], queryFn: ({ signal }) => api.get<{ items: AppNotification[]; unread: number }>('/notifications', { limit: 20 }, signal), enabled });

function useInvalidating<V>(fn: (v: V) => Promise<unknown>) {
  const qc = useQueryClient();
  return useMutation({ mutationFn: fn, onSuccess: () => void qc.invalidateQueries({ queryKey: key }) });
}

export const useMarkRead = () => useInvalidating((id: string) => api.post(`/notifications/${id}/read`));
export const useMarkAllRead = () => useInvalidating(() => api.post('/notifications/read-all'));
export const useDismiss = () => useInvalidating((id: string) => api.del(`/notifications/${id}`));

export const usePrefs = () => useQuery({ queryKey: [...key, 'prefs'], queryFn: ({ signal }) => api.get<NotificationPrefs>('/notifications/prefs', undefined, signal) });
export const useSavePrefs = () =>
  useInvalidating((b: { email?: string; channels?: Partial<NotificationPrefs['channels']>; types?: Record<string, boolean> }) => api.put<NotificationPrefs>('/notifications/prefs', b));
