import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from './client';

/** Settings > Discord: link this account to someone's Discord account, so the Tachyon helper on
 *  Discord can look up their devices, plays and reports when they ask for help. */
export interface DiscordStatus {
  linked: boolean;
  discordId: string | null;
  linkedAt: string | null;
  /** What to do with a code (the admin can word it). */
  hint: string;
}

export interface DiscordCode {
  code: string;
  expiresAt: string;
  hint: string;
}

export const useDiscordStatus = (watching = false) =>
  useQuery({
    queryKey: ['discord'],
    queryFn: () => api.get<DiscordStatus>('/me/discord'),
    // while a code is showing, notice the link as soon as it's made
    refetchInterval: watching ? 4000 : false,
  });

export function useDiscordActions() {
  const qc = useQueryClient();
  const done = () => void qc.invalidateQueries({ queryKey: ['discord'] });
  return {
    code: useMutation({ mutationFn: () => api.post<DiscordCode>('/me/discord/code', {}) }),
    unlink: useMutation({ mutationFn: () => api.del('/me/discord'), onSuccess: done }),
  };
}
