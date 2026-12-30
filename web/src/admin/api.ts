import { useInfiniteQuery, useMutation, useQuery, useQueryClient, type QueryKey } from '@tanstack/react-query';
import { api, ApiError } from '../api/client';
import { useToast } from './toast';
import { planSuggestion, type LibrarySuggestion } from './courseSetup';
import type { TitleCard } from '../api/types';
import type {
  PlaybackErrorsResponse,
  DownChannel,
  AdminCollection, BadgeConfig, CollectionInput, CollectionRules,
  AdminLibrary, About, ActivityStats, AdminSession, StopResult, StreamStop, AdminSource, AdminUser, Dashboard, HistoryItem, Invite, LibrariesResponse, LibraryInput,
  DuplicateReport, UnassignedGroup, UnassignedResponse, NewInviteInput, NewUserInput, ProbeResult, SettingsResponse, SettingValue, SyncJob, TaskInfo,
  ConfigBackup, SaveResult, SettingChange,
  CanaryResponse, RemoteCheck, RemoteInfo, RemoteNonce, SetupStatus, SourceInput, UpdateInfo, WorkersResponse,
} from './types';

export const POLL_MS = 5000;

export const ak = {
  dashboard: ['admin', 'dashboard'] as const,
  sessions: ['admin', 'sessions'] as const,
  stats: (days: number) => ['admin', 'stats', days] as const,
  history: (q: string, user: string) => ['admin', 'history', q, user] as const,
  libraries: ['admin', 'libraries'] as const,
  sources: ['admin', 'sources'] as const,
  users: ['admin', 'users'] as const,
  invites: ['admin', 'invites'] as const,
  settings: ['admin', 'settings'] as const,
  tasks: ['admin', 'tasks'] as const,
  workers: ['admin', 'workers'] as const,
  about: ['admin', 'about'] as const,
};

/** Live data: refetched every few seconds while the tab is visible. */
function live<T>(key: QueryKey, path: string, every = POLL_MS) {
  return {
    queryKey: key,
    queryFn: ({ signal }: { signal: AbortSignal }) => api.get<T>(`/admin${path}`, undefined, signal),
    refetchInterval: every,
    staleTime: Math.min(2000, every),
  };
}

export const useDashboard = () => useQuery(live<Dashboard>(ak.dashboard, '/dashboard'));
export const useSessions = () => useQuery({ ...live<{ sessions: AdminSession[] }>(ak.sessions, '/sessions'), select: (d: { sessions: AdminSession[] }) => d.sessions });
/** Stop one stream; the viewer's app shows `message` (blank: the standard wording). */
export const useStopStream = () =>
  useAct(
    ({ id, message }: { id: string; message: string }) => api.post<StopResult>(`/admin/sessions/${encodeURIComponent(id)}/stop`, { message }),
    [ak.sessions, dash, ['admin', 'stops']],
    'Stream stopped.',
  );
/** Stop every stream running now, for maintenance. */
export const useStopAllStreams = () =>
  useAct(
    ({ message }: { message: string }) => api.post<StopResult>('/admin/sessions/stop-all', { message }),
    [ak.sessions, dash, ['admin', 'stops']],
    (r) => (r.stopped === 1 ? 'Stopped 1 stream.' : `Stopped ${r.stopped} streams.`),
  );
export const useStreamStops = () => useQuery({ queryKey: ['admin', 'stops'], queryFn: ({ signal }) => api.get<{ items: StreamStop[] }>('/admin/activity/stops', { limit: 25 }, signal), select: (d) => d.items, staleTime: 10_000 });
export const useWorkers = () => useQuery(live<WorkersResponse>(ak.workers, '/workers'));
export const useTasks = () => useQuery({ ...live<{ tasks: TaskInfo[] }>(ak.tasks, '/tasks'), select: (d: { tasks: TaskInfo[] }) => d.tasks });
export const useStats = (days: number) =>
  useQuery({ queryKey: ak.stats(days), queryFn: ({ signal }) => api.get<ActivityStats>('/admin/activity/stats', { days }, signal), staleTime: 15_000 });

export function useHistory(q: string, user: string) {
  return useInfiniteQuery({
    queryKey: ak.history(q, user),
    initialPageParam: null as string | null,
    queryFn: ({ pageParam, signal }) => api.page<HistoryItem>('/admin/activity/history', { cursor: pageParam, limit: 25, params: { q, user }, signal }),
    getNextPageParam: (last) => last.nextCursor,
    staleTime: 10_000,
  });
}

export const useAdminLibraries = () => useQuery({ queryKey: ak.libraries, queryFn: ({ signal }) => api.get<LibrariesResponse>('/admin/libraries', undefined, signal), staleTime: 10_000 });
export const useAdminSources = () => useQuery(live<{ sources: AdminSource[]; jobs: SyncJob[] }>(ak.sources, '/sources', 3000));
export const useAdminUsers = () => useQuery({ queryKey: ak.users, queryFn: ({ signal }) => api.get<{ users: AdminUser[] }>('/admin/users', undefined, signal), select: (d) => d.users, staleTime: 10_000 });
export const useInvites = () => useQuery({ queryKey: ak.invites, queryFn: ({ signal }) => api.get<{ invites: Invite[] }>('/admin/invites', undefined, signal), select: (d) => d.invites, staleTime: 10_000 });
export const useSettings = () => useQuery({ queryKey: ak.settings, queryFn: ({ signal }) => api.get<SettingsResponse>('/admin/settings', undefined, signal), staleTime: 10_000 });
export const useAbout = () => useQuery({ queryKey: ak.about, queryFn: ({ signal }) => api.get<About>('/admin/about', undefined, signal), staleTime: 30_000 });

export function errorMessage(e: unknown): string {
  if (e instanceof ApiError) return e.message;
  if (e instanceof Error) return e.message;
  return 'Something went wrong.';
}

/** A mutation that refetches what it changed and tells the admin how it went. */
export function useAct<V, R = unknown>(fn: (v: V) => Promise<R>, invalidate: QueryKey[], ok?: string | ((r: R, v: V) => string)) {
  const qc = useQueryClient();
  const toast = useToast();
  return useMutation({
    mutationFn: fn,
    onSuccess: (r, v) => {
      for (const k of invalidate) void qc.invalidateQueries({ queryKey: k });
      const msg = typeof ok === 'function' ? ok(r, v) : ok;
      if (msg) toast.success(msg);
    },
    onError: (e) => toast.error(errorMessage(e)),
  });
}

const libs = ['admin', 'libraries'];
const dash = ['admin', 'dashboard'];

export const useSaveLibrary = () =>
  useAct(
    ({ id, input }: { id?: string; input: LibraryInput }) => (id ? api.put(`/admin/libraries/${id}`, input) : api.post('/admin/libraries', input)),
    [libs, dash, ['libraries']],
    (_, v) => (v.id ? 'Library saved.' : 'Library created.'),
  );
export const useLibrarySuggestions = () => useQuery({ queryKey: ['admin', 'library-suggestions'], queryFn: ({ signal }) => api.get<{ suggestions: LibrarySuggestion[] }>('/admin/libraries/suggestions', undefined, signal), select: (d) => d.suggestions, staleTime: 30_000 });
/** Create the suggested library, take its folder out of the library that holds it now, and move the files. */
export const useAddSuggestedLibrary = () =>
  useAct(
    async ({ suggestion, libraries }: { suggestion: LibrarySuggestion; libraries: AdminLibrary[] }) => {
      const plan = planSuggestion(suggestion, libraries);
      if (plan.update) await api.put(`/admin/libraries/${plan.update.id}`, plan.update.input);
      await api.post('/admin/libraries', plan.create);
      await api.post('/admin/libraries/refresh');
    },
    [libs, dash, ['libraries'], ['admin', 'library-suggestions']],
    'Courses library created. The course folders are moving into it.',
  );
const unassignedKey = ['admin', 'library-unassigned'];
export const useUnassigned = () => useQuery({ queryKey: unassignedKey, queryFn: ({ signal }) => api.get<UnassignedResponse>('/admin/libraries/unassigned', undefined, signal), staleTime: 60_000 });
/** Add a rule for the folder to a library (or a new one), then file just those files. */
export const useAddRuleFor = () =>
  useAct(
    (v: { group: UnassignedGroup; libraryId?: string; kind?: string; name?: string }) =>
      api.post<{ reassigned: number }>('/admin/libraries/suggestions/add', { source: v.group.source, pathPrefix: v.group.pathPrefix, excludePrefixes: v.group.excludePrefixes, libraryId: v.libraryId, kind: v.kind, name: v.name }),
    [libs, dash, ['libraries'], unassignedKey],
    (r, v) => `Rule added for ${v.group.source}/${v.group.pathPrefix}. ${r.reassigned.toLocaleString('en-US')} titles moved.`,
  );
export const useLeaveOut = () =>
  useAct(
    (v: { source: string; pathPrefix: string; undo?: boolean; copiesOnly?: boolean }) =>
      v.undo
        ? api.del(`/admin/libraries/left-out?source=${encodeURIComponent(v.source)}&pathPrefix=${encodeURIComponent(v.pathPrefix)}${v.copiesOnly ? '&copiesOnly=true' : ''}`)
        : api.post('/admin/libraries/left-out', { source: v.source, pathPrefix: v.pathPrefix, ...(v.copiesOnly ? { copiesOnly: true } : {}) }),
    [unassignedKey, dash],
    (_, v) => (v.undo ? 'It will be suggested again.' : 'Left out. It stays out of the suggestions.'),
  );
export const useDeleteLibrary = () => useAct((id: string) => api.del(`/admin/libraries/${id}`), [libs, dash, ['libraries'], ['admin', 'users']], 'Library deleted. Its titles are kept, unassigned.');
export const useRefreshLibraries = () =>
  useAct(() => api.post<{ reassigned: number }>('/admin/libraries/refresh'), [libs, dash, ['libraries']], (r) => `Library assignment refreshed (${r.reassigned.toLocaleString('en-US')} titles moved).`);

export const useTestSource = () => useAct((name: string) => api.post<ProbeResult>(`/admin/sources/${encodeURIComponent(name)}/test`), [ak.sources, dash]);
export const useSyncSources = () =>
  useAct((names: string[] | null) => api.post<{ jobs: SyncJob[] }>(names && names.length === 1 ? `/admin/sources/${encodeURIComponent(names[0])}/sync` : '/admin/sources/sync', names ? { sources: names } : {}), [ak.sources, ak.tasks], (r) => `Re-sync started for ${r.jobs.length} ${r.jobs.length === 1 ? 'source' : 'sources'}.`);

export interface SourceEditResult {
  saved: boolean;
  appliedNow: boolean;
  restartRequired: string[];
  canRestart: boolean;
}
export const useEditSource = () =>
  useAct(({ name, patch }: { name: string; patch: Record<string, unknown> }) => api.put<SourceEditResult>(`/admin/sources/${encodeURIComponent(name)}/settings`, patch), [ak.sources, dash], (_, v) => `Saved settings for ${v.name}.`);
export const useResetSetting = () => useAct((key: string) => api.del<SaveResult>(`/admin/settings/${encodeURIComponent(key)}`), [ak.settings, dash, settingsHistoryKey, configBackupsKey], 'Back to the default.');

const users = ['admin', 'users'];
export const useCreateUser = () => useAct((u: NewUserInput) => api.post<AdminUser>('/admin/users', u), [users], (u) => `Created ${u.name}.`);
export const useUpdateUser = () =>
  useAct(({ id, ...patch }: { id: string; name?: string; admin?: boolean; diagnostics?: boolean; libraries?: string[] | null; maxRating?: string | null; requests?: unknown }) => api.patch<AdminUser>(`/admin/users/${id}`, patch), [users, ['admin', 'invites']], 'User saved.');
export interface UserEmail { email: string | null; confirmed: boolean; pending: string | null; signInEnabled: boolean }
export const useUserEmail = (id: string) => useQuery({ queryKey: ['admin', 'user-email', id], queryFn: ({ signal }) => api.get<UserEmail>(`/admin/users/${id}/email`, undefined, signal) });
export const useSetUserEmail = () => useAct(({ id, email }: { id: string; email: string }) => api.put<UserEmail>(`/admin/users/${id}/email`, { email }), [['admin', 'user-email']], 'A confirmation link was sent. The address counts once it is opened.');
export const useClearUserEmail = () => useAct((id: string) => api.del(`/admin/users/${id}/email`), [['admin', 'user-email']], 'Email removed.');
export const useResetPassword = () => useAct(({ id, password }: { id: string; password: string }) => api.post(`/admin/users/${id}/password`, { password }), [], 'Password changed.');
export const useDeleteUser = () => useAct((id: string) => api.del(`/admin/users/${id}`), [users, dash], 'User deleted.');
export const useAddProfile = () => useAct(({ userId, name }: { userId: string; name: string }) => api.post(`/admin/users/${userId}/profiles`, { name }), [users], 'Profile added.');
export const useRenameProfile = () => useAct(({ id, name }: { id: string; name: string }) => api.patch(`/admin/profiles/${id}`, { name }), [users], 'Profile renamed.');
export const useDeleteProfile = () => useAct((id: string) => api.del(`/admin/profiles/${id}`), [users], 'Profile deleted.');

export const useCreateInvite = () => useAct((i: NewInviteInput) => api.post<Invite>('/admin/invites', i), [['admin', 'invites']]);
export const useRevokeInvite = () => useAct((code: string) => api.del(`/admin/invites/${code}`), [['admin', 'invites']], 'Invite revoked.');

export const useSaveSettings = () =>
  useAct((values: Record<string, SettingValue>) => api.put<SaveResult>('/admin/settings', values), [ak.settings, dash, settingsHistoryKey, configBackupsKey], (r) =>
    `${r.restartRequired.length ? 'Settings saved. Some changes apply after a restart.' : 'Settings saved.'}${r.file?.error ? ` But ${r.file.error}.` : ''}`,
  );

export const settingsHistoryKey = ['admin', 'settings-history'];
export const configBackupsKey = ['admin', 'config-backups'];
export const useSettingsHistory = () =>
  useQuery({ queryKey: settingsHistoryKey, queryFn: ({ signal }) => api.get<{ history: SettingChange[] }>('/admin/settings/history?limit=50', undefined, signal), select: (d) => d.history, staleTime: 5_000 });
export const useUndoSetting = () =>
  useAct((id: number) => api.post<SaveResult>(`/admin/settings/history/${id}/undo`), [ak.settings, dash, settingsHistoryKey, configBackupsKey], (r) =>
    `Put back.${r.restartRequired.length ? ' It applies after a restart.' : ''}${r.file?.error ? ` But ${r.file.error}.` : ''}`,
  );
export const useConfigBackups = () =>
  useQuery({ queryKey: configBackupsKey, queryFn: ({ signal }) => api.get<{ backups: ConfigBackup[] }>('/admin/settings/backups', undefined, signal), select: (d) => d.backups, staleTime: 5_000 });
export const useBackUpConfigNow = () => useAct(() => api.post<{ backup: string }>('/admin/settings/backups'), [configBackupsKey], 'tachyon.toml backed up.');
export const useRestoreConfigBackup = () =>
  useAct((name: string) => api.post<SaveResult & { startupChanged: boolean }>(`/admin/settings/backups/${encodeURIComponent(name)}/restore`), [ak.settings, dash, settingsHistoryKey, configBackupsKey], (r) =>
    `Restored.${r.restartRequired.length || r.startupChanged ? ' It applies after a restart.' : ''}${r.file?.error ? ` But ${r.file.error}.` : ''}`,
  );
/** Restart so saved changes apply: at once when nobody is watching, else after a 30 second warning to the apps. */
export const useRestartNow = () =>
  useAct(() => api.post<{ warned: boolean; inSecs: number }>('/admin/settings/restart'), [ak.settings], (r) =>
    r.warned ? `Restarting in ${r.inSecs} seconds. Anyone watching has been told.` : 'Restarting now. This takes a few seconds.',
  );

export const useRunTask = () => useAct((id: string) => api.post(`/admin/tasks/${id}/run`), [ak.tasks], 'Task started.');

// ---- collections and badges ----

export const useAdminCollections = () =>
  useQuery({ queryKey: ['admin', 'collections'], queryFn: ({ signal }) => api.get<{ collections: AdminCollection[]; sorts: string[] }>('/admin/collections', undefined, signal), staleTime: 5_000 });

const colls = ['admin', 'collections'];
const homeKeys = [['collections'], ['home']];
export const useSaveCollection = () =>
  useAct(({ id, input }: { id?: string; input: CollectionInput }) => (id ? api.put<AdminCollection>(`/admin/collections/${id}`, input) : api.post<AdminCollection>('/admin/collections', input)), [colls, ...homeKeys], (_, v) => (v.id ? 'Collection saved.' : 'Collection created.'));
export const useDeleteCollection = () => useAct((id: string) => api.del(`/admin/collections/${id}`), [colls, ...homeKeys], 'Collection deleted.');
export const useOrderCollections = () => useAct((ids: string[]) => api.put('/admin/collections/order', { ids }), [colls, ...homeKeys]);
export const useSyncTmdbCollections = () =>
  useAct(() => api.post<{ created: number; existing: number }>('/admin/collections/sync-tmdb'), [colls, ...homeKeys], (r) => `${r.created} TMDB collections created, ${r.existing} already there.`);

/** Live preview: what these rules select right now. */
export function usePreview(kind: string, rules: CollectionRules, titleIds: string[]) {
  return useQuery({
    queryKey: ['admin', 'collection-preview', kind, rules, titleIds],
    queryFn: () => api.post<{ count: number; items: TitleCard[] }>('/admin/collections/preview', { kind, rules, titleIds }),
    placeholderData: (prev) => prev,
    retry: false,
  });
}

export const useBadgeConfig = () => useQuery({ queryKey: ['admin', 'badges'], queryFn: ({ signal }) => api.get<{ config: BadgeConfig; defaults: BadgeConfig }>('/admin/badges', undefined, signal) });
export const useSaveBadges = () => useAct((c: BadgeConfig) => api.put<BadgeConfig>('/admin/badges', c), [['admin', 'badges'], ['libraries'], ['home']], 'Badge rules saved.');

/** Titles with redundant copies and the space they use (read-only). */
export const useDuplicates = (offset: number, limit = 25) =>
  useQuery({ queryKey: ['admin', 'duplicates', offset, limit], queryFn: ({ signal }) => api.get<DuplicateReport>('/admin/duplicates', { offset, limit }, signal), staleTime: 30_000, placeholderData: (prev) => prev });

// ---- health canary ----

const canaryKey = (days: number) => ['admin', 'canary', days] as const;
export const useCanary = (days: number) => useQuery({ queryKey: canaryKey(days), queryFn: ({ signal }) => api.get<CanaryResponse>('/admin/health/canary', { days }, signal), refetchInterval: 30_000, staleTime: 10_000 });
export const usePlaybackErrors = (days: number) => useQuery({ queryKey: ['admin', 'playback-errors', days] as const, queryFn: ({ signal }) => api.get<PlaybackErrorsResponse>('/admin/playback-errors', { days }, signal), refetchInterval: 60_000, staleTime: 15_000 });
export const useDownChannels = () => useQuery({ queryKey: ['admin', 'down-channels'] as const, queryFn: ({ signal }) => api.get<{ items: DownChannel[]; downAfter: number }>('/admin/livetv/down-channels', undefined, signal), refetchInterval: 60_000, staleTime: 15_000 });
/** Run the checks now; waits for them (up to a minute). */
export const useRunCanary = () => useAct(() => api.post<{ ok: boolean }>('/admin/health/canary/run'), [['admin', 'canary'], ak.tasks], (r) => (r.ok ? 'Health check done: all good.' : 'Health check done: something failed.'));

// ---- first-run setup ----

const setupKey = ['admin', 'setup'];
export const useSetupStatus = () => useQuery({ queryKey: setupKey, queryFn: ({ signal }) => api.get<SetupStatus>('/admin/setup', undefined, signal), staleTime: 0 });
/** Try a source without saving it. */
export const useTestNewSource = () => useAct((b: SourceInput) => api.post<ProbeResult>('/admin/sources/test', b), []);
export const useAddSource = () =>
  useAct((b: SourceInput) => api.post<{ name: string; restartRequired: boolean }>('/admin/sources', b), [setupKey, ak.sources, ak.libraries, dash], (r) => `Added ${r.name}.`);
export const useRemoveSource = () => useAct((name: string) => api.del(`/admin/sources/${encodeURIComponent(name)}`), [setupKey, ak.sources, ak.libraries, dash], 'Source removed.');
export const useSetTmdbKey = () =>
  useAct((apiKey: string) => api.post<{ configured: boolean; verified?: boolean; restartRequired: boolean }>('/admin/setup/tmdb', { apiKey }), [setupKey], (r) =>
    !r.configured ? 'Key removed.' : r.verified ? 'TMDB accepted the key.' : 'Key saved (TMDB could not be reached to check it).',
  );
export const useRestartServer = () => useAct(() => api.post('/admin/restart'), []);

// ---- remote access and updates ----

export const useRemoteInfo = () => useQuery({ queryKey: ['admin', 'remote'], queryFn: ({ signal }) => api.get<RemoteInfo>('/admin/remote', undefined, signal), staleTime: 5_000 });
export const useRemoteNonce = () => useAct((publicUrl?: string) => api.post<RemoteNonce>('/admin/remote/nonce', publicUrl ? { publicUrl } : {}), []);
export const useRemoteCheck = () => useAct((b: { nonce: string; ok: boolean; error?: string }) => api.post<RemoteCheck>('/admin/remote/check', b), []);
/** The server checks GitHub at most every 12 hours; asking more often just reads its answer. */
export const useUpdate = () =>
  useQuery({ queryKey: ['admin', 'update'], queryFn: ({ signal }) => api.get<UpdateInfo>('/admin/update', undefined, signal), staleTime: 10 * 60_000, refetchInterval: 30 * 60_000, retry: false });
