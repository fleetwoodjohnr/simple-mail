import { useEffect, useRef, useState } from 'react'
import { Archive, Clock, Mail, MailOpen, Paperclip, Reply, Star, Trash2 } from 'lucide-react'
import { api, type Row } from '../lib/ipc'
import { fullDate, when } from '../lib/format'
import { Btn, CtxContent, CtxItem, CtxMenu, CtxSep, CtxSub, CtxTrigger, IconBtn, cx } from '../ui'
import { act, attempt, compose, nextMonday, openRow, reload, morning } from './actions'
import { get, set, useApp } from './store'

const HEIGHT = 68

export const snoozes = () => [
  { label: 'Later today (3 hours)', until: Math.floor(Date.now() / 1000) + 3 * 3600 },
  { label: 'Tomorrow morning', until: morning(1) },
  { label: 'Next week', until: nextMonday() },
  { label: 'In a month', until: morning(30) },
]

export function MoveItems({ ids, kind }: { ids: () => number[]; kind: 'move' | 'label' }) {
  const folders = useApp((s) => s.folders)
  const rows = useApp((s) => s.rows)
  const accounts = new Set(rows.filter((r) => ids().includes(r.id)).map((r) => r.account_id))
  // A folder belongs to one account, so it can only take that account's mail.
  const list = accounts.size === 1 ? folders.filter((f) => accounts.has(f.account_id) && !['sent', 'drafts', 'all'].includes(f.role)) : []
  if (!list.length) return <CtxItem disabled>{accounts.size > 1 ? 'Select mail from one account' : 'No folders'}</CtxItem>
  return (
    <>
      {list.map((f) => (
        <CtxItem key={f.id} onSelect={() => void act({ kind, folder: f.id }, ids())}>
          {f.label}
        </CtxItem>
      ))}
    </>
  )
}

function RowMenu({ row }: { row: Row }) {
  const selected = useApp((s) => s.selected)
  const view = useApp((s) => s.view)
  const ids = () => (selected.includes(row.id) ? selected : [row.id])
  const bin = view === 'trash' || view === 'spam'
  return (
    <CtxContent>
      <CtxItem shortcut="e" onSelect={() => void act({ kind: 'archive' }, ids())}>Archive</CtxItem>
      {(bin || view === 'archive') && <CtxItem onSelect={() => void act({ kind: 'inbox' }, ids())}>Move to Inbox</CtxItem>}
      <CtxItem shortcut="Delete" onSelect={() => void act({ kind: bin ? 'delete' : 'trash' }, ids())}>{bin ? 'Delete for good' : 'Move to Trash'}</CtxItem>
      <CtxItem onSelect={() => void act({ kind: 'spam' }, ids())}>Mark as spam</CtxItem>
      <CtxSep />
      <CtxItem onSelect={() => void act({ kind: 'read', on: row.unread }, ids())}>{row.unread ? 'Mark as read' : 'Mark as unread'}</CtxItem>
      <CtxItem onSelect={() => void act({ kind: 'star', on: !row.flagged }, ids())}>{row.flagged ? 'Remove star' : 'Star'}</CtxItem>
      <CtxSub label="Snooze">
        {snoozes().map((s) => (
          <CtxItem key={s.label} onSelect={() => void act({ kind: 'snooze', until: s.until }, ids())}>{s.label}</CtxItem>
        ))}
      </CtxSub>
      <CtxSub label="Move to"><MoveItems ids={ids} kind="move" /></CtxSub>
      <CtxSub label="Label"><MoveItems ids={ids} kind="label" /></CtxSub>
      <CtxSep />
      <CtxItem
        onSelect={() =>
          set({ panel: 'rules', editing: { id: 0, name: `Mail from ${row.from_addr}`, enabled: true, account_id: null, all: true, conditions: [{ field: 'from', test: 'is', value: row.from_addr }], actions: [{ kind: 'archive' }] } })
        }
      >
        Make a rule for this sender…
      </CtxItem>
    </CtxContent>
  )
}

function RowView({ row, top, color, narrowed }: { row: Row; top: number; color?: string; narrowed: boolean }) {
  const open = useApp((s) => s.open === row.id)
  const cursor = useApp((s) => s.cursor === row.id)
  const selected = useApp((s) => s.selected.includes(row.id))
  const sent = useApp((s) => s.view === 'sent')
  const who = sent ? `To: ${row.recipients}` : row.from_name || row.from_addr

  const click = (e: React.MouseEvent) => {
    const { selected, rows, cursor } = get()
    if (e.ctrlKey || e.metaKey) set({ cursor: row.id, selected: selected.includes(row.id) ? selected.filter((i) => i !== row.id) : [...selected, row.id] })
    else if (e.shiftKey && cursor !== null) {
      const a = rows.findIndex((r) => r.id === cursor)
      const b = rows.findIndex((r) => r.id === row.id)
      set({ selected: rows.slice(Math.min(a, b), Math.max(a, b) + 1).map((r) => r.id) })
    } else {
      set({ selected: [] })
      void openRow(row.id)
    }
  }

  return (
    <CtxMenu>
      <CtxTrigger asChild>
        <div
          role="option"
          aria-selected={selected || open}
          draggable
          onDragStart={(e) => e.dataTransfer.setData('text/x-rows', JSON.stringify(get().selected.includes(row.id) ? get().selected : [row.id]))}
          onClick={click}
          onContextMenu={() => set({ cursor: row.id })}
          style={{ top, height: HEIGHT }}
          className={cx(
            'group absolute inset-x-0 flex cursor-default gap-2.5 border-b border-border px-3 py-2',
            selected || open ? 'bg-accent-soft' : 'hover:bg-hover',
            cursor && 'shadow-[inset_2px_0_0_var(--accent)]'
          )}
        >
          <span className="mt-1.5 size-2 shrink-0 rounded-full" style={{ background: row.unread ? 'var(--accent)' : 'transparent' }} />
          <div className="min-w-0 flex-1 leading-snug">
            <div className="flex items-center gap-2">
              <span className={cx('min-w-0 flex-1 truncate', row.unread && 'font-semibold')}>{who}</span>
              {row.count > 1 && <span className="text-[11px] tabular-nums text-text-3">{row.count}</span>}
              {row.answered && <Reply className="size-3 text-text-3" />}
              {row.attach && <Paperclip className="size-3 text-text-3" />}
              {row.flagged && <Star className="size-3 fill-warn text-warn" />}
              {!narrowed && color && <span className="size-1.5 rounded-full" style={{ background: color }} />}
              <span className="shrink-0 text-[11.5px] text-text-3 group-hover:invisible" title={fullDate(row.date)}>{when(row.date)}</span>
            </div>
            <div className={cx('truncate', row.unread ? 'font-medium' : 'text-text-2')}>
              {row.nudge && <span className="mr-1.5 rounded bg-warn/15 px-1 text-[11px] font-semibold text-warn">No reply yet</span>}
              {row.subject || '(no subject)'}
            </div>
            <div className="truncate text-[12px] text-text-3">{row.snippet}</div>
          </div>
          <div className="absolute right-2 top-1 hidden gap-0.5 rounded-md bg-elev shadow-sm group-hover:flex" onClick={(e) => e.stopPropagation()}>
            <IconBtn label="Archive" size="sm" onClick={() => void act({ kind: 'archive' }, [row.id])}><Archive className="size-3.5" /></IconBtn>
            <IconBtn label="Move to Trash" size="sm" onClick={() => void act({ kind: 'trash' }, [row.id])}><Trash2 className="size-3.5" /></IconBtn>
            <IconBtn label={row.unread ? 'Mark as read' : 'Mark as unread'} size="sm" onClick={() => void act({ kind: 'read', on: row.unread }, [row.id])}>
              {row.unread ? <MailOpen className="size-3.5" /> : <Mail className="size-3.5" />}
            </IconBtn>
            <IconBtn label="Snooze until tomorrow" size="sm" onClick={() => void act({ kind: 'snooze', until: morning(1) }, [row.id])}><Clock className="size-3.5" /></IconBtn>
          </div>
        </div>
      </CtxTrigger>
      <RowMenu row={row} />
    </CtxMenu>
  )
}

/** Drafts and the outbox live on this computer, not in a server folder. */
function LocalList() {
  const view = useApp((s) => s.view)
  const drafts = useApp((s) => s.drafts)
  const outbox = useApp((s) => s.outbox)
  if (view === 'outbox')
    return (
      <ul>
        {outbox.map((o) => (
          <li key={o.id} className="border-b border-border px-4 py-2">
            <div className="truncate font-medium">{o.subject || '(no subject)'}</div>
            <div className="truncate text-text-2">{o.to}</div>
            <div className={cx('text-[12px]', o.error ? 'text-danger' : 'text-text-3')}>{o.error || `Sends ${fullDate(o.send_at)}`}</div>
            <Btn size="sm" className="mt-1.5" onClick={() => void attempt(async () => compose(await api.unsend(o.id)))}>Edit</Btn>
          </li>
        ))}
      </ul>
    )
  return (
    <ul>
      {drafts.map((d) => (
        <li key={d.id} className="flex items-center gap-2 border-b border-border px-4 py-2 hover:bg-hover">
          <button className="min-w-0 flex-1 text-left" onClick={() => compose(d)}>
            <div className="truncate font-medium">{d.subject || '(no subject)'}</div>
            <div className="truncate text-text-2">{d.to || 'No recipient yet'}</div>
          </button>
          <IconBtn label="Delete draft" onClick={() => void attempt(() => api.deleteDraft(d.id!))}><Trash2 className="size-4" /></IconBtn>
        </li>
      ))}
    </ul>
  )
}

export function MessageList() {
  const rows = useApp((s) => s.rows)
  const view = useApp((s) => s.view)
  const query = useApp((s) => s.query)
  const account = useApp((s) => s.account)
  const accounts = useApp((s) => s.accounts)
  const cursor = useApp((s) => s.cursor)
  const selected = useApp((s) => s.selected)
  const drafts = useApp((s) => s.drafts.length)
  const scroller = useRef<HTMLDivElement>(null)
  const [top, setTop] = useState(0)
  const [height, setHeight] = useState(800)
  const local = view === 'outbox' || (view === 'drafts' && !query)

  useEffect(() => {
    const el = scroller.current!
    const watch = new ResizeObserver(() => setHeight(el.clientHeight))
    watch.observe(el)
    return () => watch.disconnect()
  }, [])
  useEffect(() => {
    scroller.current!.scrollTop = 0
    setTop(0)
  }, [view, account, query])
  // Keyboard movement keeps the cursor in sight.
  useEffect(() => {
    const el = scroller.current!
    const at = get().rows.findIndex((r) => r.id === cursor)
    if (at < 0) return
    if (at * HEIGHT < el.scrollTop) el.scrollTop = at * HEIGHT
    else if ((at + 1) * HEIGHT > el.scrollTop + el.clientHeight) el.scrollTop = (at + 1) * HEIGHT - el.clientHeight
  }, [cursor])

  const scroll = (e: React.UIEvent<HTMLDivElement>) => {
    const el = e.currentTarget
    setTop(el.scrollTop)
    // Near the end: read further back.
    if (rows.length >= get().limit && el.scrollTop + el.clientHeight > el.scrollHeight - 2000) {
      set({ limit: get().limit + 1000 })
      void reload()
    }
  }

  // Only the rows in view exist.
  const first = Math.max(0, Math.floor(top / HEIGHT) - 5)
  const visible = rows.slice(first, first + Math.ceil(height / HEIGHT) + 10)
  const colors = new Map(accounts.map((a) => [a.id, a.color]))

  return (
    <section aria-label="Messages" className="flex w-[clamp(280px,30vw,440px)] shrink-0 flex-col border-r border-border bg-panel">
      {selected.length > 1 && (
        <div className="flex items-center gap-1 border-b border-border bg-panel-2 px-3 py-1.5 text-[12px]">
          <span className="flex-1 font-medium">{selected.length} selected</span>
          <Btn size="sm" variant="ghost" onClick={() => void act({ kind: 'archive' })}>Archive</Btn>
          <Btn size="sm" variant="ghost" onClick={() => void act({ kind: 'read', on: true })}>Read</Btn>
          <Btn size="sm" variant="ghost" onClick={() => void act({ kind: 'trash' })}>Trash</Btn>
          <Btn size="sm" variant="ghost" onClick={() => set({ selected: [] })}>Clear</Btn>
        </div>
      )}
      <div ref={scroller} onScroll={scroll} role="listbox" aria-multiselectable aria-label="Conversations" className="relative min-h-0 flex-1 overflow-y-auto">
        {local ? (
          <LocalList />
        ) : (
          <div className="relative" style={{ height: rows.length * HEIGHT }}>
            {visible.map((row, i) => (
              <RowView key={row.id} row={row} top={(first + i) * HEIGHT} color={colors.get(row.account_id)} narrowed={account !== null || accounts.length < 2} />
            ))}
          </div>
        )}
        {(local ? (view === 'drafts' ? !drafts : false) : !rows.length) && (
          <p className="absolute inset-x-0 top-24 text-center text-text-3">{query ? 'Nothing matches your search' : view === 'inbox' ? 'All caught up' : 'Nothing here'}</p>
        )}
      </div>
    </section>
  )
}
