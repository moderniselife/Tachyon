import { IconDownload } from '../components/Icons';
import { Menu, type MenuItem } from '../components/Menu';
import type { TitleCard } from '../api/types';
import { fmtBytes } from '../lib/format';
import { copyErrorText, queuedMessage, useCopyOverview, useQueueCopy } from './copy';
import { ToastProvider, useToast } from './toast';
import './admin.css';

interface Props {
  titleId: string;
  kind: string;
  title: string;
  /** On a show page: the season shown, for "this season". */
  season?: TitleCard;
  /** The version picked in the picker (movies and episodes); null = the best remote one. */
  versionId?: string | null;
}

/** What the menu offers for a kind of title. */
export function copyChoices(kind: string, title: string, season?: { id: string; title: string }, versionId?: string | null): { key: string; label: string; ids: string[]; fileId?: string | null }[] {
  switch (kind) {
    case 'movie':
      return [{ key: 'movie', label: 'This movie', ids: [], fileId: versionId }];
    case 'episode':
      return [{ key: 'episode', label: 'This episode', ids: [], fileId: versionId }];
    case 'season':
      return [{ key: 'season', label: `All of ${title}`, ids: [] }];
    case 'show':
      return [
        ...(season ? [{ key: 'season', label: `${season.title}`, ids: [season.id] }] : []),
        { key: 'show', label: `Every episode of ${title}`, ids: [] },
      ];
    default:
      return [];
  }
}

function Menu_({ titleId, kind, title, season, versionId }: Props) {
  const toast = useToast();
  const overview = useCopyOverview();
  const queue = useQueueCopy();
  const ready = !!overview.data?.settings.destination;
  const choices = copyChoices(kind, title, season, versionId);
  if (choices.length === 0) return null;
  const run = (ids: string[], fileId?: string | null) => {
    queue.mutate(
      { titleIds: ids.length ? ids : [titleId], fileId },
      { onSuccess: (q) => (q.created ? toast.success(queuedMessage(q, (n) => fmtBytes(n, 1))) : toast.info(queuedMessage(q, (n) => fmtBytes(n, 1)))), onError: (e) => toast.error(copyErrorText(e)) },
    );
  };
  const items: MenuItem[] = ready
    ? choices.map((c) => ({ key: c.key, label: c.label, action: true, disabled: queue.isPending, onSelect: () => run(c.ids, c.fileId) }))
    : [{ key: 'setup', label: 'Choose a local destination first', hint: 'Admin > Copies', action: true, href: '/admin/copies' }];
  return (
    <Menu
      heading="Copy to local storage"
      align="start"
      items={items}
      button={({ props }) => (
        <button type="button" className="btn focusable" {...props}><IconDownload size={20} />Copy to local storage</button>
      )}
    />
  );
}

/** Admin-only action on a title page: pull this movie, season, show or episode from its remote
 *  source onto local disk. Loaded only for admins. */
export default function CopyToLocal(props: Props) {
  return (
    <ToastProvider>
      <Menu_ {...props} />
    </ToastProvider>
  );
}
