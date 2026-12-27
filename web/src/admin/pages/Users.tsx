import { useState, type FormEvent } from 'react';
import { useQuery } from '@tanstack/react-query';
import { api } from '../../api/client';
import { joinLink } from '../../lib/inviteLink';
import { QrCode } from '../../components/QrCode';
import { usePageTitle } from '../../lib/usePageTitle';
import {
  useAct, useAddProfile, useClearUserEmail, useSetUserEmail, useUserEmail, useAdminLibraries, useAdminUsers, useCreateInvite, useCreateUser, useDeleteProfile, useDeleteUser, useInvites, useRenameProfile, useResetPassword,
  useRevokeInvite, useUpdateUser,
} from '../api';
import { fmtAccess, fmtDateTime, fmtRelative, initials } from '../format';
import { ICopy, IEdit, ITrash } from '../icons';
import { useSortable, type SortValue } from '../sort';
import { validatePassword, validateProfileName, validateUsername } from '../validate';
import { useToast } from '../toast';
import { Async, Card, Check, DataTable, Empty, Field, Fieldset, Modal, PageHeader, Pill, Toggle, useConfirm, useCopy, type Column } from '../ui';
import type { AdminLibrary, AdminUser, Invite } from '../types';
import { SecurityLog, UserSessions } from '../AccountSecurityAdmin';
import { defaultRequestPerms, parseQuota, RequestPerms, type UserRequestPerms } from '../RequestPerms';

type Lib = Pick<AdminLibrary, 'id' | 'name'>;

/** "All libraries" or a list of ticks. `null` means every library. */
function AccessPicker({ libraries, value, onChange }: { libraries: Lib[]; value: string[] | null; onChange: (v: string[] | null) => void }) {
  const all = value === null;
  return (
    <Fieldset legend="Library access" hint="People only see titles from the libraries ticked here. Admins always see everything.">
      <Check checked={all} onChange={(on) => onChange(on ? null : libraries.map((l) => l.id))}>All libraries, including ones added later</Check>
      {!all && (
        <div className="ad-checks">
          {libraries.map((l) => <Check key={l.id} checked={value.includes(l.id)} onChange={(on) => onChange(on ? [...value, l.id] : value.filter((x) => x !== l.id))}>{l.name}</Check>)}
          {!libraries.length && <span className="ad-muted">There are no libraries yet.</span>}
        </div>
      )}
    </Fieldset>
  );
}

function CreateUser({ libraries, onClose }: { libraries: Lib[]; onClose: () => void }) {
  const create = useCreateUser();
  const [name, setName] = useState('');
  const [password, setPassword] = useState('');
  const [email, setEmail] = useState('');
  const [admin, setAdmin] = useState(false);
  const [access, setAccess] = useState<string[] | null>(null);
  const [shown, setShown] = useState(false);
  const nameErr = validateUsername(name);
  const byEmail = !password && email.includes('@');
  const passErr = byEmail ? null : validatePassword(password);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    setShown(true);
    if (nameErr || passErr) return;
    create.mutate({ name: name.trim(), ...(password ? { password } : {}), ...(email.trim() ? { email: email.trim() } : {}), admin, libraries: admin ? null : access }, { onSuccess: onClose });
  };
  return (
    <Modal title="Add a user" onClose={onClose} onSubmit={submit} footer={<><button type="button" className="btn focusable" onClick={onClose}>Cancel</button><button type="submit" className="btn btn-primary focusable" disabled={create.isPending}>{create.isPending ? 'Creating…' : 'Create user'}</button></>}>
      <Field label="Username" error={shown ? nameErr : null}><input className="field ad-input" value={name} onChange={(e) => setName(e.target.value)} autoComplete="off" autoCapitalize="none" autoFocus maxLength={64} /></Field>
      <Field label="Password" hint="At least 10 characters. Optional when you add an email: they then sign in by email only." error={shown ? passErr : null}><input className="field ad-input" type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoComplete="new-password" /></Field>
      <Field label="Email (optional)" hint="We send a link to confirm it. It is used only once they open it."><input className="field ad-input" type="email" value={email} onChange={(e) => setEmail(e.target.value)} autoComplete="off" /></Field>
      <Toggle checked={admin} onChange={setAdmin} label="Administrator" description="Can open this admin panel and change anything." />
      {!admin && <AccessPicker libraries={libraries} value={access} onChange={setAccess} />}
    </Modal>
  );
}

function ProfileRow({ user, p, canDelete }: { user: AdminUser; p: { id: string; name: string }; canDelete: boolean }) {
  const rename = useRenameProfile();
  const del = useDeleteProfile();
  const confirm = useConfirm();
  const [name, setName] = useState(p.name);
  const err = validateProfileName(name);
  return (
    <li className="ad-profile-row">
      <span className="ad-avatar" aria-hidden="true">{initials(p.name)}</span>
      <Field label={`Profile name for ${p.name}`} error={name !== p.name ? err : null}>
        <input className="field ad-input" value={name} onChange={(e) => setName(e.target.value)} maxLength={40} />
      </Field>
      <button type="button" className="btn btn-sm focusable" disabled={name.trim() === p.name || !!err || rename.isPending} onClick={() => rename.mutate({ id: p.id, name: name.trim() })}>Rename</button>
      <button
        type="button"
        className="icon-btn ad-danger focusable"
        disabled={!canDelete}
        title={canDelete ? undefined : 'A user needs at least one profile'}
        aria-label={`Delete profile ${p.name}`}
        onClick={async () => {
          if (await confirm({ title: `Delete the profile ${p.name}?`, body: `${user.name} loses this profile's watch history and progress.`, confirmLabel: 'Delete profile', danger: true })) del.mutate(p.id);
        }}
      >
        <ITrash />
      </button>
    </li>
  );
}

function UserEmailSection({ userId }: { userId: string }) {
  const q = useUserEmail(userId);
  const set = useSetUserEmail();
  const clear = useClearUserEmail();
  const [email, setEmail] = useState('');
  const m = q.data;
  return (
    <section className="ad-subsection" aria-labelledby="em-h">
      <h3 id="em-h">Email</h3>
      <p className="ad-muted">
        {m?.email ? `Confirmed: ${m.email}.` : 'No confirmed email.'}
        {m?.pending ? ` Waiting for the link sent to ${m.pending} to be opened.` : ''}
        {m && !m.signInEnabled ? ' Signing in by email is off (Settings > General).' : ''}
      </p>
      <div className="ad-inline">
        <Field label="Email address"><input className="field ad-input" type="email" value={email} onChange={(e) => setEmail(e.target.value)} autoComplete="off" /></Field>
        <button type="button" className="btn focusable" disabled={!email.includes('@') || set.isPending} onClick={() => set.mutate({ id: userId, email: email.trim() }, { onSuccess: () => setEmail('') })}>Send confirmation link</button>
        {m?.email && <button type="button" className="btn focusable" disabled={clear.isPending} onClick={() => clear.mutate(userId)}>Remove email</button>}
      </div>
    </section>
  );
}

/** The person's Discord account, so their votes in an update poll there count as theirs. */
function UserDiscordSection({ userId }: { userId: string }) {
  const q = useQuery({ queryKey: ['admin', 'users', 'discord'], queryFn: ({ signal }) => api.get<{ links: Record<string, string> }>('/admin/users/discord', undefined, signal) });
  const [id, setId] = useState('');
  const linked = q.data?.links[userId];
  const set = useAct((discordId: string) => api.put(`/admin/users/${userId}/discord`, { discordId }), [['admin', 'users', 'discord']], 'Discord account linked.');
  const clear = useAct(() => api.del(`/admin/users/${userId}/discord`), [['admin', 'users', 'discord']], 'Discord account unlinked.');
  const bad = id !== '' && !/^\d{5,32}$/.test(id.trim());
  return (
    <section className="ad-subsection" aria-labelledby="dc-h">
      <h3 id="dc-h">Discord</h3>
      <p className="ad-muted">{linked ? `Linked to Discord user ${linked}.` : 'Not linked.'} With a Discord bot set up (About), their votes in the update poll count as theirs. Right-click their name in Discord with developer mode on and choose Copy User ID.</p>
      <div className="ad-inline">
        <Field label="Discord user ID" error={bad ? 'A Discord user ID is only digits.' : null}><input className="field ad-input" inputMode="numeric" value={id} onChange={(e) => setId(e.target.value)} autoComplete="off" /></Field>
        <button type="button" className="btn focusable" disabled={!id.trim() || bad || set.isPending} onClick={() => set.mutate(id.trim(), { onSuccess: () => setId('') })}>Link</button>
        {linked && <button type="button" className="btn focusable" disabled={clear.isPending} onClick={() => clear.mutate()}>Unlink</button>}
      </div>
    </section>
  );
}

function EditUser({ user, libraries, me, onClose }: { user: AdminUser; libraries: Lib[]; me: boolean; onClose: () => void }) {
  const update = useUpdateUser();
  const reset = useResetPassword();
  const addProfile = useAddProfile();
  const del = useDeleteUser();
  const confirm = useConfirm();
  const [name, setName] = useState(user.name);
  const [admin, setAdmin] = useState(user.admin);
  const [diagnostics, setDiagnostics] = useState(!!user.diagnostics);
  const [access, setAccess] = useState<string[] | null>(user.libraries);
  const [rp, setRp] = useState<UserRequestPerms>({ ...defaultRequestPerms, ...(user.requests ?? {}) });
  const [password, setPassword] = useState('');
  const [newProfile, setNewProfile] = useState('');
  const [shown, setShown] = useState(false);
  const nameErr = validateUsername(name);
  const passErr = password ? validatePassword(password) : null;
  const dirty = name.trim() !== user.name || admin !== user.admin || diagnostics !== !!user.diagnostics || JSON.stringify(access) !== JSON.stringify(user.libraries) || JSON.stringify(rp) !== JSON.stringify({ ...defaultRequestPerms, ...(user.requests ?? {}) });

  const save = (e: FormEvent) => {
    e.preventDefault();
    setShown(true);
    if (nameErr) return;
    const bad = (q: UserRequestPerms['movieQuota']) => q !== null && parseQuota(String(q.limit), String(q.days)) === undefined;
    if (bad(rp.movieQuota) || bad(rp.seriesQuota)) return;
    update.mutate({ id: user.id, name: name.trim(), admin, diagnostics: !admin && diagnostics, libraries: access, requests: rp }, { onSuccess: onClose });
  };
  const changePassword = () => {
    setShown(true);
    if (!password || passErr) return;
    reset.mutate({ id: user.id, password }, { onSuccess: () => setPassword('') });
  };
  return (
    <Modal title={`Manage ${user.name}`} onClose={onClose} onSubmit={save} side footer={
      <>
        <button
          type="button"
          className="btn btn-danger focusable ad-push-left"
          disabled={me}
          title={me ? 'You cannot delete your own account' : undefined}
          onClick={async () => {
            if (await confirm({ title: `Delete ${user.name}?`, body: 'Their account, profiles and watch history are removed. This cannot be undone.', confirmLabel: 'Delete user', danger: true })) del.mutate(user.id, { onSuccess: onClose });
          }}
        >
          Delete user
        </button>
        <button type="button" className="btn focusable" onClick={onClose}>Close</button>
        <button type="submit" className="btn btn-primary focusable" disabled={!dirty || update.isPending}>{update.isPending ? 'Saving…' : 'Save changes'}</button>
      </>
    }>
      <div className="ad-form-row">
        <Field label="Username" error={shown ? nameErr : null}><input className="field ad-input" value={name} onChange={(e) => setName(e.target.value)} maxLength={64} /></Field>
        <div className="ad-field"><Toggle checked={admin} onChange={setAdmin} label="Administrator" description={me ? 'You cannot remove your own admin access.' : 'Can open this admin panel.'} /></div>
      </div>
      {!admin && (
        <div className="ad-field">
          <Toggle
            checked={diagnostics}
            onChange={setDiagnostics}
            label="Diagnostics (look only)"
            description="Can read the server's logs, sessions, history and tasks to help find problems, with keys and passwords taken out of the logs. Can't change anything, not even its own watch history. For a support bot."
          />
        </div>
      )}
      {!admin && <AccessPicker libraries={libraries} value={access} onChange={setAccess} />}
      <RequestPerms value={rp} onChange={setRp} admin={admin} />
      <section className="ad-subsection" aria-labelledby="pw-h">
        <h3 id="pw-h">Reset password</h3>
        <div className="ad-inline">
          <Field label="New password" error={shown ? passErr : null}><input className="field ad-input" type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoComplete="new-password" /></Field>
          <button type="button" className="btn focusable" disabled={!password || reset.isPending} onClick={changePassword}>Set password</button>
        </div>
      </section>
      <UserEmailSection userId={user.id} />
      <UserDiscordSection userId={user.id} />
      <UserSessions userId={user.id} />
      <section className="ad-subsection" aria-labelledby="pr-h">
        <h3 id="pr-h">Profiles</h3>
        <ul className="ad-profile-list">
          {user.profiles.map((p) => <ProfileRow key={p.id} user={user} p={p} canDelete={user.profiles.length > 1} />)}
        </ul>
        <div className="ad-inline">
          <Field label="New profile" error={newProfile && validateProfileName(newProfile)}><input className="field ad-input" value={newProfile} onChange={(e) => setNewProfile(e.target.value)} maxLength={40} placeholder="Kids" /></Field>
          <button type="button" className="btn focusable" disabled={!newProfile.trim() || !!validateProfileName(newProfile) || addProfile.isPending} onClick={() => addProfile.mutate({ userId: user.id, name: newProfile.trim() }, { onSuccess: () => setNewProfile('') })}>Add profile</button>
        </div>
      </section>
    </Modal>
  );
}

const EXPIRY: { hours: number; label: string }[] = [
  { hours: 24, label: '1 day' },
  { hours: 72, label: '3 days' },
  { hours: 168, label: '1 week' },
  { hours: 720, label: '30 days' },
];

/** The link to send: the one that opens the app. Without a public URL it uses the address this page was opened at, which only works at home. */
export function inviteLink(i: Invite): string {
  return i.joinLink ?? joinLink(window.location.origin, i.code);
}

function CreateInvite({ libraries, onClose }: { libraries: Lib[]; onClose: () => void }) {
  const create = useCreateInvite();
  const [hours, setHours] = useState(72);
  const [uses, setUses] = useState('1');
  const [note, setNote] = useState('');
  const [access, setAccess] = useState<string[] | null>(null);
  const [made, setMade] = useState<Invite | null>(null);
  const copy = useCopy();
  const toast = useToast();
  const usesN = Number(uses);
  const usesErr = !Number.isInteger(usesN) || usesN < 1 || usesN > 1000 ? 'Use a whole number from 1 to 1000.' : null;
  const [shown, setShown] = useState(false);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    setShown(true);
    if (usesErr) return;
    create.mutate({ expiresInHours: hours, maxUses: usesN, libraries: access, note: note.trim() || undefined }, { onSuccess: setMade });
  };
  if (made) {
    const link = inviteLink(made);
    return (
      <Modal title="Invite created" onClose={onClose} footer={<button type="button" className="btn btn-primary focusable" onClick={onClose}>Done</button>}>
        <p>Send this link. It works {made.maxUses === 1 ? 'once' : `${made.maxUses} times`} and expires {fmtRelative(made.expiresAt)}.</p>
        {made.publicUrlSet === false && (
          <p className="ad-warn" role="note">No public address is set, so friends outside your home network can't reach this server with this link. It uses the address you are on now, which works at home only. Set one in Settings, Remote access, Public URL.</p>
        )}
        <div className="ad-qr"><QrCode text={link} label="QR code of the invite link" className="ad-qr-img" /></div>
        <div className="ad-link-box">
          <input className="field ad-input ad-mono" readOnly value={link} aria-label="Invite link" onFocus={(e) => e.currentTarget.select()} />
          <button type="button" className="btn focusable" onClick={() => copy(link, () => toast.success('Link copied.'), () => toast.error('Could not copy. Select the link and copy it by hand.'))}><ICopy size={18} />Copy</button>
        </div>
        <p className="ad-hint">Code: <span className="ad-mono">{made.code}</span></p>
      </Modal>
    );
  }
  return (
    <Modal title="Create an invite" onClose={onClose} onSubmit={submit} footer={<><button type="button" className="btn focusable" onClick={onClose}>Cancel</button><button type="submit" className="btn btn-primary focusable" disabled={create.isPending}>{create.isPending ? 'Creating…' : 'Create invite'}</button></>}>
      <div className="ad-form-row">
        <Field label="Expires after">
          <select className="field ad-input" value={hours} onChange={(e) => setHours(Number(e.target.value))}>
            {EXPIRY.map((x) => <option key={x.hours} value={x.hours}>{x.label}</option>)}
          </select>
        </Field>
        <Field label="Number of uses" error={shown ? usesErr : null}><input className="field ad-input" inputMode="numeric" value={uses} onChange={(e) => setUses(e.target.value)} /></Field>
      </div>
      <Field label="Note" hint="Only you see this, for example who it is for."><input className="field ad-input" value={note} onChange={(e) => setNote(e.target.value)} maxLength={120} /></Field>
      <AccessPicker libraries={libraries} value={access} onChange={setAccess} />
    </Modal>
  );
}

const userValue = (u: AdminUser, key: string): SortValue => (key === 'role' ? u.admin : key === 'last' ? u.lastPlayed && Date.parse(u.lastPlayed) : key === 'created' ? Date.parse(u.createdAt) : key === 'profiles' ? u.profiles.length : (u as unknown as Record<string, SortValue>)[key]);

export default function Users() {
  usePageTitle('Users & invites');
  const users = useAdminUsers();
  const invites = useInvites();
  const libs = useAdminLibraries();
  const revoke = useRevokeInvite();
  const confirm = useConfirm();
  const copy = useCopy();
  const toast = useToast();
  const [creating, setCreating] = useState(false);
  const [inviting, setInviting] = useState(false);
  const [editing, setEditing] = useState<string | null>(null);
  const libraries: Lib[] = libs.data?.libraries ?? [];
  const { sorted, sort, toggle } = useSortable(users.data, userValue, { key: 'name', dir: 'asc' });
  const me = (() => {
    try {
      return (JSON.parse(window.localStorage.getItem('tachyon.user') ?? 'null') as { id?: string } | null)?.id ?? null;
    } catch {
      return null;
    }
  })();
  const names = (ids: string[] | null) => (ids === null ? [] : ids.map((id) => libraries.find((l) => l.id === id)?.name).filter(Boolean) as string[]);

  const userCols: Column<AdminUser>[] = [
    { key: 'name', header: 'User', sortable: true, cell: (u) => <div className="ad-user"><span className="ad-avatar" aria-hidden="true">{initials(u.name)}</span><strong>{u.name}</strong></div> },
    { key: 'role', header: 'Role', sortable: true, cell: (u) => <Pill tone={u.admin ? 'accent' : 'muted'}>{u.admin ? 'Admin' : u.diagnostics ? 'Diagnostics' : 'Member'}</Pill> },
    { key: 'access', header: 'Libraries', cell: (u) => <span title={names(u.libraries).join(', ')}>{u.admin ? 'All libraries' : fmtAccess(u.libraries, libraries.length)}</span> },
    { key: 'profiles', header: 'Profiles', sortable: true, cell: (u) => <span className="ad-clip" title={u.profiles.map((p) => p.name).join(', ')}>{u.profiles.map((p) => p.name).join(', ')}</span> },
    { key: 'last', header: 'Last played', sortable: true, cell: (u) => fmtRelative(u.lastPlayed) },
    { key: 'created', header: 'Joined', sortable: true, cell: (u) => fmtDateTime(u.createdAt).split(',')[0] },
    { key: 'actions', header: <span className="sr-only">Actions</span>, label: '', align: 'right', cell: (u) => <button type="button" className="btn btn-sm focusable" onClick={() => setEditing(u.id)} aria-label={`Manage ${u.name}`}><IEdit size={16} />Manage</button> },
  ];

  const inviteCols: Column<Invite>[] = [
    { key: 'code', header: 'Invite', cell: (i) => <div className="ad-cell-stack"><span className="ad-mono">{i.code}</span><span>{i.note ?? ''}</span></div> },
    { key: 'access', header: 'Libraries', cell: (i) => fmtAccess(i.libraries, libraries.length) },
    { key: 'uses', header: 'Uses', cell: (i) => `${i.uses} of ${i.maxUses}` },
    { key: 'expires', header: 'Expires', cell: (i) => <span title={fmtDateTime(i.expiresAt)}>{fmtRelative(i.expiresAt)}</span> },
    { key: 'status', header: 'Status', cell: (i) => <Pill tone={i.status === 'active' ? 'ok' : 'muted'}>{i.status === 'active' ? 'Active' : i.status === 'used' ? 'Used up' : 'Expired'}</Pill> },
    {
      key: 'actions',
      header: <span className="sr-only">Actions</span>,
      label: '',
      align: 'right',
      cell: (i) => (
        <div className="ad-row-actions">
          {i.status === 'active' && <button type="button" className="icon-btn focusable" aria-label={`Copy link for invite ${i.code}`} onClick={() => copy(inviteLink(i), () => toast.success('Link copied.'), () => toast.error('Could not copy the link.'))}><ICopy /></button>}
          <button
            type="button"
            className="icon-btn ad-danger focusable"
            aria-label={`Revoke invite ${i.code}`}
            onClick={async () => {
              if (await confirm({ title: 'Revoke this invite?', body: 'The link stops working straight away. Accounts already created with it stay.', confirmLabel: 'Revoke', danger: true })) revoke.mutate(i.code);
            }}
          >
            <ITrash />
          </button>
        </div>
      ),
    },
  ];

  const editUser = users.data?.find((u) => u.id === editing);
  return (
    <>
      <PageHeader title="Users & Invites" subtitle="Who can sign in, and which libraries they can see." actions={<><button type="button" className="btn focusable" onClick={() => setInviting(true)}>Create invite</button><button type="button" className="btn btn-primary focusable" onClick={() => setCreating(true)}>Add user</button></>} />
      <Card title="Users" pad={false}>
        <Async q={users}>{() => <DataTable columns={userCols} rows={sorted} rowKey={(u) => u.id} sort={sort} onSort={toggle} caption="Users" empty={<Empty>No users.</Empty>} />}</Async>
      </Card>
      <Card title="Invites" pad={false}>
        <Async q={invites}>{(rows) => <DataTable columns={inviteCols} rows={rows} rowKey={(i) => i.code} caption="Invites" empty={<Empty action={<button type="button" className="btn focusable" onClick={() => setInviting(true)}>Create invite</button>}>No invites. Make one to let a friend sign up without you creating their account.</Empty>} />}</Async>
      </Card>
      <SecurityLog />
      {creating && <CreateUser libraries={libraries} onClose={() => setCreating(false)} />}
      {inviting && <CreateInvite libraries={libraries} onClose={() => setInviting(false)} />}
      {editUser && <EditUser key={editUser.id} user={editUser} libraries={libraries} me={editUser.id === me} onClose={() => setEditing(null)} />}
    </>
  );
}
