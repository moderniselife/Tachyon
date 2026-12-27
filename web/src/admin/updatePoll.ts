// The server-update poll on the About page: what waits, how the vote stands, and the settings.
import { useQuery } from '@tanstack/react-query';
import { api } from '../api/client';

export interface PollChoice { id: string; label: string; at: number; votes: number }
export interface PollDecided { choice: string; at: number; installAt: number; by: string }
export interface UpdatePollInfo {
  config: {
    enabled: boolean;
    timezone: string;
    roughMatch: boolean;
    bot: { hasToken: boolean; guildId: string; channelId: string };
    discord: 'bot' | 'webhook' | 'none';
  };
  waiting: { commit: string; stagedAt: number; changes: string[]; urgent: boolean } | null;
  poll: {
    open: boolean;
    urgent: boolean;
    createdAt: number;
    closesAt: number;
    deadline: number;
    choices: PollChoice[];
    votes: number;
    appVotes: number;
    decided: PollDecided | null;
    postedToDiscord: boolean;
    postError: string | null;
    countsUnreadable: boolean;
  } | null;
  installAt: number | null;
}

export const pollKey = ['admin', 'update-poll'];
export const useUpdatePoll = () =>
  useQuery({ queryKey: pollKey, queryFn: ({ signal }) => api.get<UpdatePollInfo>('/admin/update-poll', undefined, signal), refetchInterval: 15_000 });

/** How the decision was reached, in words. */
export function decidedBy(by: string): string {
  switch (by) {
    case 'everyone': return 'everyone watching had voted';
    case 'votes': return 'the vote closed';
    case 'none': return 'nobody voted, so the default of three hours applies';
    case 'admin': return 'an admin chose it';
    case 'urgent': return 'it is an urgent fix';
    default: return by;
  }
}

/** A time from the server (unix seconds) the way an admin reads it: "Tue 3:00 am". */
export function whenText(atSecs: number, locale?: string): string {
  return new Date(atSecs * 1000).toLocaleString(locale, { weekday: 'short', hour: 'numeric', minute: '2-digit' });
}

/** The label of a decided choice. */
export function choiceLabel(info: UpdatePollInfo, id: string): string {
  return info.poll?.choices.find((c) => c.id === id)?.label ?? id;
}

export interface DiscordItem { id: string; name: string }
export interface BotTest { ok: boolean; error?: string; missing: string[] }
