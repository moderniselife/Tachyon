import { useState } from 'react';
import { mediaUrl } from '../../api/client';
import { Link, useNavigate } from 'react-router-dom';
import { usePageTitle } from '../../lib/usePageTitle';
import { Async, Card, DataTable, Empty, PageHeader, Pill, useConfirm, type Column } from '../ui';
import { useChannels, useDeleteChannel, useReplan, useToggleChannel } from '../channelsApi';
import { classificationLabel, kindLabel, type AdminChannel } from '../channels';
import { CreateWithAi, SuggestLineup } from './ChannelAi';
import { LastImport, SyndicateImport, TunarrImport } from './ChannelImports';
import '../channels.css';

const timeOf = (iso: string) => new Date(iso).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', hour12: false });

export function ChannelLogo({ c }: { c: Pick<AdminChannel, 'logo' | 'name'> }) {
  // A logo that no longer loads (an imported Tunarr address, say) falls back to the monogram.
  const [failed, setFailed] = useState<string | null>(null);
  return c.logo && failed !== c.logo ? (
    <img className="ch-logo" src={mediaUrl(c.logo, 160) ?? c.logo} alt="" loading="lazy" onError={() => setFailed(c.logo ?? null)} />
  ) : (
    <span className="ch-logo" aria-hidden="true">{c.name.trim().slice(0, 1).toUpperCase()}</span>
  );
}

type Dialog = 'tunarr' | 'syndicate' | 'ai' | 'lineup' | null;

export default function Channels() {
  usePageTitle('Channels');
  const q = useChannels();
  const nav = useNavigate();
  const confirm = useConfirm();
  const toggle = useToggleChannel();
  const del = useDeleteChannel();
  const replan = useReplan();
  const [dialog, setDialog] = useState<Dialog>(null);

  const columns: Column<AdminChannel>[] = [
    { key: 'number', header: 'Number', label: 'Number', cell: (c) => <span className="ch-num">{c.number}</span> },
    { key: 'name', header: 'Channel', label: 'Channel', cell: (c) => <span className="ch-name"><ChannelLogo c={c} /><span><Link to={`/admin/channels/${c.id}`} className="ad-link"><strong>{c.name}</strong></Link>{c.groupTitle && <small>{c.groupTitle}</small>}</span></span> },
    { key: 'kind', header: 'Kind', label: 'Kind', cell: (c) => <div className="ad-pills"><Pill>{kindLabel(c.kind)}</Pill>{c.origin === 'tunarr' && <Pill title="Imported from Tunarr">Tunarr</Pill>}{c.origin === 'syndicate' && <Pill title="Imported from Syndicate">Syndicate</Pill>}</div> },
    { key: 'policy', header: 'Rules', label: 'Rules', cell: (c) => classificationLabel(c.classification) },
    { key: 'now', header: 'Now playing', label: 'Now playing', cell: (c) => (c.nowPlaying ? <span className="ch-now"><span>{c.nowPlaying.title}</span><small>{c.nowPlaying.label ? `${c.nowPlaying.label} · ` : ''}until {timeOf(c.nowPlaying.endsAt)}</small></span> : <span className="ad-muted">{c.enabled ? (c.empty ? 'Empty \u2014 add content' : c.active ? 'Off air' : 'Nothing to play yet') : 'Off'}</span>) },
    { key: 'enabled', header: 'Enabled', label: 'Enabled', cell: (c) => <button type="button" role="switch" aria-checked={c.enabled} aria-label={`${c.name} enabled`} className={`ad-switch focusable ${c.enabled ? 'is-on' : ''}`} disabled={toggle.isPending} onClick={() => toggle.mutate({ id: c.id, enabled: !c.enabled })}><i /></button> },
    {
      key: 'actions', header: <span className="sr-only">Actions</span>, align: 'right', cell: (c) => (
        <span className="ad-actions">
          <Link to={`/admin/channels/${c.id}`} className="btn btn-sm focusable">Edit</Link>
          <button type="button" className="btn btn-sm btn-danger focusable" onClick={async () => { if (await confirm({ title: `Delete ${c.name}?`, body: 'The channel and its planned schedule are removed. Your library is not touched.', confirmLabel: 'Delete', danger: true })) del.mutate(c.id); }}>Delete</button>
        </span>
      ),
    },
  ];

  return (
    <div className="ad-stack">
      <PageHeader
        title="Channels"
        subtitle={
          <>
            Built-in TV channels that Tachyon programmes from your library. Broadcast and streamed channels (HDHomeRun, M3U playlists,
            web folders like i.mjh.nz) come from tuners in <Link to="/admin/livetv">Live TV</Link>.
          </>
        }
        actions={
          <>
            <button type="button" className="btn btn-sm focusable" disabled={replan.isPending} onClick={() => replan.mutate(null)}>{replan.isPending ? 'Replanning…' : 'Replan all'}</button>
            <button type="button" className="btn btn-sm focusable" onClick={() => setDialog('tunarr')}>Import from Tunarr</button>
            <button type="button" className="btn btn-sm focusable" onClick={() => setDialog('syndicate')}>Import Syndicate config</button>
            <button type="button" className="btn btn-sm focusable" onClick={() => setDialog('lineup')}>Suggest a lineup</button>
            <button type="button" className="btn btn-sm focusable" onClick={() => setDialog('ai')}>Create with AI</button>
            <button type="button" className="btn btn-primary btn-sm focusable" onClick={() => nav('/admin/channels/new')}>New channel</button>
          </>
        }
      />
      <Card pad={false}>
        <div className="is-numbered"><Async q={q}>
          {(rows) => (
            <DataTable
              caption="Channels"
              rows={rows}
              rowKey={(c) => String(c.id)}
              columns={columns}
              empty={<Empty action={<button type="button" className="btn btn-primary btn-sm focusable" onClick={() => nav('/admin/channels/new')}>New channel</button>}>No channels yet. Make one, ask AI for a lineup, or import from Tunarr or Syndicate.</Empty>}
            />
          )}
        </Async></div>
      </Card>
      <LastImport />
      {dialog === 'tunarr' && <TunarrImport onClose={() => setDialog(null)} />}
      {dialog === 'syndicate' && <SyndicateImport onClose={() => setDialog(null)} />}
      {dialog === 'ai' && <CreateWithAi onClose={() => setDialog(null)} />}
      {dialog === 'lineup' && <SuggestLineup onClose={() => setDialog(null)} />}
    </div>
  );
}
