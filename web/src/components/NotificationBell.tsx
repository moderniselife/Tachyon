import { useEffect } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { useMarkAllRead, useMarkRead, useNotifications, useUnread } from '../api/notifications';
import { ago, unreadBadge } from '../lib/requestFlow';
import { IconBell } from './Icons';
import { Menu, type MenuItem } from './Menu';

/** The bell in the top bar: unread count, the latest notifications, mark as read. */
export function NotificationBell() {
  const unread = useUnread();
  const list = useNotifications(true);
  const read = useMarkRead();
  const readAll = useMarkAllRead();
  const qc = useQueryClient();
  const n = unread.data?.unread ?? 0;
  // A new notification arrived: refresh the list behind the count.
  useEffect(() => void qc.invalidateQueries({ queryKey: ['notifications', 'list'] }), [n, qc]);
  if (unread.isError) return null;
  const items: MenuItem[] = (list.data?.items ?? []).map((x) => ({
    key: x.id,
    label: (
      <span className={`notif-row ${x.read ? '' : 'is-unread'}`}>
        <strong>{x.title}</strong>
        <span className="notif-body">{x.body}</span>
        <span className="notif-when">{ago(x.createdAt)}</span>
      </span>
    ),
    href: x.link ?? undefined,
    action: true,
    onSelect: () => {
      if (!x.read) read.mutate(x.id);
    },
  }));
  if (items.length === 0) items.push({ key: 'none', label: <span className="notif-empty">Nothing new</span>, action: true, disabled: true });
  items.push({ key: 'issues', label: 'Issues', href: '/issues', action: true });
  return (
    <Menu
      heading="Notifications"
      className="notif-menu"
      items={items}
      footer={n > 0 ? <button type="button" className="btn btn-sm focusable notif-all" onClick={() => readAll.mutate()}>Mark all as read</button> : undefined}
      button={({ props }) => (
        <button type="button" className="iconbtn notif-bell focusable" aria-label={n > 0 ? `Notifications, ${n} unread` : 'Notifications'} {...props}>
          <IconBell size={20} />
          {n > 0 && <span className="notif-badge" aria-hidden="true">{unreadBadge(n)}</span>}
        </button>
      )}
    />
  );
}
