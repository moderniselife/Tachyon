import { useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { IconEdit } from '../../components/Icons';
import { Menu } from '../../components/Menu';
import { ToastProvider } from '../toast';
import { ConfirmProvider, useConfirm } from '../ui';
import { useEditView, useSplit, useUnlock } from '../edit';
import { ArtworkDialog } from './Artwork';
import { EditDetailsDialog } from './EditDetails';
import { FixMatchDialog } from './FixMatch';
import { MergeDialog } from './Merge';
import '../admin.css';

type Dialog = 'details' | 'match' | 'artwork' | 'merge' | null;

function Tools({ id, kind }: { id: string; kind: string }) {
  const [dialog, setDialog] = useState<Dialog>(null);
  const view = useEditView(id);
  const unlock = useUnlock(id);
  const navigate = useNavigate();
  const v = view.data;
  const top = kind === 'movie' || kind === 'show';
  const locked = v?.lockedFields.length ?? 0;
  const close = () => setDialog(null);

  return (
    <>
      <Menu
        heading="Edit metadata"
        align="start"
        items={[
          { key: 'details', label: 'Edit details', action: true, onSelect: () => setDialog('details') },
          ...(top ? [{ key: 'match', label: 'Fix match', hint: v?.match.needsReview ? 'needs review' : undefined, action: true, onSelect: () => setDialog('match') }] : []),
          { key: 'art', label: 'Choose artwork', action: true, onSelect: () => setDialog('artwork') },
          { key: 'unlock', label: 'Unlock all', hint: locked ? `${locked} locked` : undefined, action: true, disabled: locked === 0, onSelect: () => unlock.mutate(['all']) },
          ...(top ? [{ key: 'merge', label: 'Merge into…', action: true, onSelect: () => setDialog('merge') }] : []),
        ]}
        button={({ props }) => <button type="button" className="btn focusable" {...props}><IconEdit size={20} />Edit</button>}
      />
      {dialog === 'details' && v && <EditDetailsDialog view={v} onClose={close} />}
      {dialog === 'match' && top && v && <FixMatchDialog id={id} title={v.title} year={v.year} kind={kind as 'movie' | 'show'} matched={v.match.matched} onClose={close} />}
      {dialog === 'artwork' && v && <ArtworkDialog view={v} onClose={close} />}
      {dialog === 'merge' && v && <MergeDialog view={v} onClose={close} onMerged={(into) => { close(); navigate(`/title/${into}`, { replace: true }); }} />}
    </>
  );
}

function Split({ fileId }: { fileId: string }) {
  const split = useSplit();
  const confirm = useConfirm();
  const navigate = useNavigate();
  const go = async () => {
    const ok = await confirm({
      title: 'Split this version out?',
      body: 'The version you picked moves into a title of its own, named from its file. Use this when it is a different film that was filed here by mistake. Watch history stays with this title.',
      confirmLabel: 'Split',
    });
    if (ok) split.mutate(fileId, { onSuccess: (r) => navigate(`/title/${r.titleId}`) });
  };
  return <button type="button" className="btn btn-sm focusable" disabled={split.isPending} onClick={() => void go()} title="Move the version picked here into a title of its own">Split this version</button>;
}

/** Next to the version picker: move the picked version out into its own title. Admins only. */
export function SplitVersion({ fileId }: { fileId: string }) {
  return (
    <ToastProvider>
      <ConfirmProvider>
        <Split fileId={fileId} />
      </ConfirmProvider>
    </ToastProvider>
  );
}

/** The admin-only Edit menu on a title page. Loaded only for admins. */
export default function TitleTools(props: { id: string; kind: string }) {
  return (
    <ToastProvider>
      <ConfirmProvider>
        <Tools {...props} />
      </ConfirmProvider>
    </ToastProvider>
  );
}
