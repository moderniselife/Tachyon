import { useState } from 'react';
import { Link } from 'react-router-dom';
import { fmtBytes } from '../../lib/format';
import { usePageTitle } from '../../lib/usePageTitle';
import { useDuplicates } from '../api';
import { Async, Card, PageHeader, Pill, Stat } from '../ui';
import type { DuplicateItem } from '../types';

const PAGE = 25;

function itemName(i: DuplicateItem): string {
  return i.kind === 'episode' ? `${i.showTitle ?? 'Show'} ${i.code ?? ''} ${i.title}`.trim() : `${i.title}${i.year ? ` (${i.year})` : ''}`;
}

function Item({ i }: { i: DuplicateItem }) {
  return (
    <li className="dup-item">
      <div className="dup-head">
        <Link to={`/title/${i.titleId}`} className="focusable"><strong>{itemName(i)}</strong></Link>
        <Pill tone="warn">{fmtBytes(i.reclaimableBytes, 1)} redundant</Pill>
      </div>
      <ul className="dup-copies">
        {i.copies.map((c) => (
          <li key={c.fileId} className={c.redundant ? 'is-redundant' : ''}>
            <span className="dup-label">{c.label}</span>
            <span className="ad-muted">{fmtBytes(c.size, 1)} · score {c.score} · {c.storage}</span>
            <code className="dup-path" title={c.path}>{c.path}</code>
            {c.redundant ? <Pill tone="bad" title="Same edition, and another copy is the same or better in every way">Redundant</Pill> : <Pill tone="ok">Keep</Pill>}
          </li>
        ))}
      </ul>
    </li>
  );
}

export default function Duplicates() {
  usePageTitle('Duplicates');
  const [offset, setOffset] = useState(0);
  const q = useDuplicates(offset, PAGE);
  return (
    <>
      <PageHeader title="Duplicates" subtitle="Titles with copies that are the same edition and no better than another copy in any way. This report only reads: nothing is deleted." />
      <Async q={q}>
        {(d) => (
          <>
            <div className="ad-stats">
              <Stat label="Titles with redundant copies" value={d.titles.toLocaleString('en-US')} />
              <Stat label="Redundant files" value={d.redundantFiles.toLocaleString('en-US')} />
              <Stat label="Space they use" value={fmtBytes(d.reclaimableBytes, 1)} />
            </div>
            <Card title="Redundant copies">
              {d.items.length === 0 ? (
                <p className="ad-muted">{d.titles === 0 ? 'No redundant copies. Every title has one copy, or its copies differ in edition or quality.' : 'No more titles.'}</p>
              ) : (
                <ul className="dup-list">{d.items.map((i) => <Item key={i.titleId} i={i} />)}</ul>
              )}
              {d.titles > PAGE && (
                <div className="dup-pager">
                  <button type="button" className="btn btn-sm focusable" disabled={offset === 0} onClick={() => setOffset(Math.max(0, offset - PAGE))}>Previous</button>
                  <span className="ad-muted">{offset + 1}-{Math.min(offset + PAGE, d.titles)} of {d.titles}</span>
                  <button type="button" className="btn btn-sm focusable" disabled={offset + PAGE >= d.titles} onClick={() => setOffset(offset + PAGE)}>Next</button>
                </div>
              )}
            </Card>
          </>
        )}
      </Async>
    </>
  );
}
