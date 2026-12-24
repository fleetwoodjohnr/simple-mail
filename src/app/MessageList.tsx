import { useEffect, useMemo, useRef, useState, type ComponentType, type ReactNode } from 'react'
import { Archive, ArrowUp, BookmarkPlus, Clock, ListChecks, Mail, MailOpen, Paperclip, Reply, SlidersHorizontal, Star, Trash2, X } from 'lucide-react'
import { api, type Row } from '../lib/ipc'
import { fullDate, when } from '../lib/format'
import { GROUPS, NO_FILTER, accountLabel, filterChips, filterQuery, groupOf, readViews, sameLook, type Group } from '../lib/mail'
import { Avatar, Btn, Chip, CtxContent, CtxItem, CtxMenu, CtxSep, CtxSub, CtxTrigger, IconBtn, Menu, MenuContent, MenuItem, MenuTrigger, Pop, PopContent, PopTrigger, Select, cx } from '../ui'
import { accountNames, act, attempt, compose, currentLook, nextMonday, newView, openRow, reload, morning, saveView, setFilter, setGroup } from './actions'
import { TagChip, TagItems } from './Tags'
import { FilterFields, PLACES } from './Views'
import { senderRule } from './Rules'
import { get, set, toast, useApp } from './store'

const HEIGHTS = { spacious: 84, compact: 56 }
const HEADING = 36

export const snoozes = () => [
  { label: 'Later today (3 hours)', until: Math.floor(Date.now() / 1000) + 3 * 3600 },
  { label: 'Tomorrow morning', until: morning(1) },
  { label: 'Next week', until: nextMonday() },
  { label: 'In a month', until: morning(30) },
]

/** The entries of a "Move to" menu, in whichever kind of menu it is. */
export function MoveItems({ ids, kind, Item }: { ids: () => number[]; kind: 'move' | 'label'; Item: ComponentType<{ disabled?: boolean; onSelect?: () => void; children: ReactNode }> }) {
  const folders = useApp((s) => s.folders)
  const rows = useApp((s) => s.rows)
  const accounts = new Set(rows.filter((r) => ids().includes(r.id)).map((r) => r.account_id))
  // A folder belongs to one account, so it can only take that account's mail.
  const list = accounts.size === 1 ? folders.filter((f) => accounts.has(f.account_id) && !['sent', 'drafts', 'all'].includes(f.role)) : []
  if (!list.length) return <Item disabled>{accounts.size > 1 ? 'Select mail from one account' : 'No folders'}</Item>
  return (
    <>
      {list.map((f) => (
        <Item key={f.id} onSelect={() => void act({ kind, folder: f.id }, ids())}>
          {f.label}
        </Item>
      ))}
    </>
  )
}

/** The person's own word on a sender, over the rating's. */
function ImportanceItems({ addr }: { addr: string }) {
  const judge = (important: boolean | null, said: string) => () => void attempt(async () => (await api.setImportance(addr, important), toast(said)))
  return (
    <>
      <CtxItem onSelect={judge(true, `Mail from ${addr} is now always important`)}>Always important</CtxItem>
      <CtxItem onSelect={judge(false, `Mail from ${addr} can now always wait`)}>Never important</CtxItem>
      <CtxItem onSelect={judge(null, 'Rated from your habits again')}>Decide from my habits</CtxItem>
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
      <CtxSub label="Move to"><MoveItems ids={ids} kind="move" Item={CtxItem} /></CtxSub>
      <CtxSub label="Copy to"><MoveItems ids={ids} kind="label" Item={CtxItem} /></CtxSub>
      <CtxSub label="Tag"><TagItems ids={ids} has={(t) => row.tags.includes(t)} Item={CtxItem} /></CtxSub>
      <CtxSep />
      <CtxSub label="Importance"><ImportanceItems addr={row.from_addr} /></CtxSub>
      <CtxItem
        onSelect={() =>
          set({ editing: senderRule(row.from_addr) })
        }
      >
        Make a rule for this sender…
      </CtxItem>
    </CtxContent>
  )
}

function RowView({ row, top, height, color, narrowed }: { row: Row; top: number; height: number; color?: string; narrowed: boolean }) {
  const open = useApp((s) => s.open === row.id)
  const cursor = useApp((s) => s.cursor === row.id)
  const selected = useApp((s) => s.selected.includes(row.id))
  const sent = useApp((s) => s.view === 'sent')
  const compact = height === HEIGHTS.compact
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
          style={{ top, height }}
          className={cx(
            'group absolute inset-x-2 flex cursor-default gap-3 rounded-[10px] pl-5 pr-3',
            compact ? 'py-1.5' : 'py-3',
            selected || open ? 'bg-accent-soft' : 'hover:bg-hover',
            cursor && 'shadow-[inset_0_0_0_1.5px_color-mix(in_oklab,var(--accent)_45%,transparent)]'
          )}
        >
          {row.unread && <span className="absolute left-2 top-1/2 -mt-1 size-2 rounded-full bg-accent"><span className="sr-only">Unread</span></span>}
          {!compact && <Avatar name={sent ? row.recipients : row.from_name} addr={sent ? row.recipients : row.from_addr} />}
          <div className="min-w-0 flex-1 leading-[1.45]">
            <div className="flex items-center gap-2">
              <span className={cx('min-w-0 flex-1 truncate text-[13.5px]', row.unread ? 'font-semibold' : 'text-text-2')}>{who}</span>
              {row.count > 1 && <span className="rounded-md bg-hover px-1.5 text-[11px] tabular-nums text-text-2">{row.count}</span>}
              {row.level === 2 && <ArrowUp className="size-3.5 text-accent-ink" aria-label="Important"><title>Important</title></ArrowUp>}
              {row.answered && <Reply className="size-3.5 text-text-3" />}
              {row.attach && <Paperclip className="size-3.5 text-text-3" />}
              {row.flagged && <Star className="size-3.5 fill-warn text-warn" />}
              {!narrowed && color && <span className="size-1.5 rounded-full" style={{ background: color }} />}
              <span className={cx('shrink-0 text-[12px] tabular-nums group-hover:invisible', row.unread ? 'font-medium text-accent-ink' : 'text-text-3')} title={fullDate(row.date)}>{when(row.date)}</span>
            </div>
            <div className={cx('truncate', row.unread ? 'font-medium' : 'text-text-2')}>
              {row.nudge && <span className="mr-1.5 rounded bg-warn/15 px-1 text-[11px] font-semibold text-warn">No reply yet</span>}
              {compact && row.tags.slice(0, 2).map((t) => <span key={t} className="mr-1.5"><TagChip name={t} /></span>)}
              {row.subject || '(no subject)'}
              {compact && <span className="font-normal text-text-3"> {row.snippet}</span>}
            </div>
            {!compact && (
              <div className="flex items-center gap-1.5">
                {row.tags.slice(0, 2).map((t) => <TagChip key={t} name={t} />)}
                <span className="truncate text-[12.5px] text-text-3">{row.snippet}</span>
              </div>
            )}
          </div>
          <div className="absolute right-2 top-1.5 hidden gap-0.5 rounded-lg bg-elev p-0.5 shadow-[var(--shadow-pop)] group-hover:flex" onClick={(e) => e.stopPropagation()}>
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
      <ul className="px-2">
        {outbox.map((o) => (
          <li key={o.id} className="rounded-[10px] px-3 py-2.5 hover:bg-hover">
            <div className="truncate font-medium">{o.subject || '(no subject)'}</div>
            <div className="truncate text-text-2">{o.to}</div>
            <div className={cx('text-[12px]', o.error ? 'text-danger' : 'text-text-3')}>{o.error || `Sends ${fullDate(o.send_at)}`}</div>
            <Btn size="sm" className="mt-1.5" onClick={() => void attempt(async () => compose(await api.unsend(o.id)))}>Edit</Btn>
          </li>
        ))}
      </ul>
    )
  return (
    <ul className="px-2">
      {drafts.map((d) => (
        <li key={d.id} className="flex items-center gap-2 rounded-[10px] px-3 py-2.5 hover:bg-hover">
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

/** What the list on screen is called. */
function useTitle(): { title: string; detail: string } {
  const { view, query, savedView, settings, folders, accounts, account } = useApp()
  const saved = readViews(settings?.views).find((v) => v.id === savedView)
  const whose = accounts.find((a) => a.id === account)
  const place = view.startsWith('folder:') ? folders.find((f) => `folder:${f.id}` === view)?.label : view.startsWith('tag:') ? view.slice(4) : ([...PLACES, ['drafts', 'Drafts'], ['outbox', 'Outbox'], ['unread', 'Unread']] as [string, string][]).find((p) => p[0] === view)?.[1]
  return { title: saved?.name ?? (query ? 'Search results' : (place ?? 'Mail')), detail: whose && accounts.length > 1 ? accountLabel(whose, accounts) : '' }
}

function ListHead({ local }: { local: boolean }) {
  const filter = useApp((s) => s.filter)
  const group = useApp((s) => s.group)
  const rows = useApp((s) => s.rows)
  const more = useApp((s) => s.rows.length >= s.limit)
  const saved = useApp((s) => s.savedView)
  const stored = useApp((s) => s.settings?.views)
  const { title, detail } = useTitle()
  const view = useMemo(() => readViews(stored), [stored]).find((v) => v.id === saved)
  const changed = view && !sameLook(currentLook(), { ...view, query: view.query.trim() })
  const chips = filterChips(filter)
  const unread = rows.filter((r) => r.unread).length
  // These have a button of their own.
  const quick = (c: (typeof chips)[number]) => (c.key === 'read' && filter.read === 'unread') || (c.key === 'importance' && filter.importance === 'important') || c.key === 'waiting'
  const others = chips.filter((c) => !quick(c))
  const saveNew = () => set({ dialog: { kind: 'view', view: newView(), isNew: true } })
  return (
    <header className="shrink-0 px-4 pb-2 pt-3.5">
      <div className="flex items-center gap-1">
        <div className="min-w-0 flex-1">
          <h1 className="truncate text-[17px] font-semibold tracking-[-0.015em]">{title}</h1>
          {!local && <p className="truncate text-[12px] text-text-3">{[detail, `${rows.length.toLocaleString()}${more ? '+' : ''} ${rows.length === 1 ? 'conversation' : 'conversations'}${unread ? `, ${unread} unread` : ''}`].filter(Boolean).join(': ')}</p>}
        </div>
        {!local && (
          <>
            <Select small aria-label="Group by" title="Group by" value={group} onChange={(e) => setGroup(e.target.value as Group)} className="w-[104px]">
              {Object.entries(GROUPS).map(([value, label]) => <option key={value} value={value}>{label}</option>)}
            </Select>
            <Pop>
              <PopTrigger asChild><IconBtn label="More filters" active={others.length > 0}><SlidersHorizontal className="size-4" /></IconBtn></PopTrigger>
              <PopContent align="end" aria-label="Filters" className="w-[340px] !p-4"><FilterFields filter={filter} onChange={setFilter} /></PopContent>
            </Pop>
            <IconBtn label="Save as a view" onClick={saveNew}><BookmarkPlus className="size-4" /></IconBtn>
          </>
        )}
      </div>
      {!local && (
        <div role="toolbar" aria-label="Filter" className="mt-2.5 flex flex-wrap items-center gap-1.5">
          <Chip on={filter.read === 'unread'} onClick={() => setFilter({ read: filter.read === 'unread' ? '' : 'unread' })}>Unread</Chip>
          <Chip on={filter.importance === 'important'} onClick={() => setFilter({ importance: filter.importance === 'important' ? '' : 'important' })}>Important</Chip>
          <Chip on={filter.waiting} onClick={() => setFilter({ waiting: !filter.waiting })}>Needs my reply</Chip>
          {others.map((c) => (
            <Chip key={c.key} on aria-label={`Remove filter: ${c.label}`} onClick={() => setFilter({ [c.key]: NO_FILTER[c.key] })}>
              <span className="max-w-40 truncate">{c.label}</span> <X className="size-3" />
            </Chip>
          ))}
          {chips.length > 0 && <button type="button" className="rounded-md px-1.5 py-1 text-[12px] font-medium text-accent-ink hover:underline" onClick={() => setFilter(NO_FILTER)}>Clear</button>}
        </div>
      )}
      {changed && (
        <div className="mt-2.5 flex items-center gap-1 rounded-[10px] bg-accent-soft py-1 pl-3 pr-1 text-[12px]">
          <span className="min-w-0 flex-1 truncate">This view has changed</span>
          <Btn size="sm" variant="ghost" onClick={saveNew}>Save as new view</Btn>
          <Btn size="sm" variant="primary" onClick={() => void saveView({ ...view, ...currentLook() }).then(() => toast('View saved'))}>Save changes</Btn>
        </div>
      )}
    </header>
  )
}

/** What can be done to everything that is selected. */
function SelectionBar() {
  const selected = useApp((s) => s.selected)
  const rows = useApp((s) => s.rows)
  const ids = () => get().selected
  const tagged = (tag: string) => rows.filter((r) => selected.includes(r.id)).every((r) => r.tags.includes(tag))
  return (
    <div role="toolbar" aria-label="Selected conversations" className="mx-2 mb-1 flex shrink-0 items-center gap-0.5 rounded-[10px] bg-panel-2 py-1 pl-3 pr-1 text-[12.5px]">
      <span className="min-w-0 flex-1 truncate font-medium">{selected.length} selected</span>
      <IconBtn label="Archive selected" onClick={() => void act({ kind: 'archive' })}><Archive className="size-4" /></IconBtn>
      <IconBtn label="Mark selected as read" onClick={() => void act({ kind: 'read', on: true })}><MailOpen className="size-4" /></IconBtn>
      <IconBtn label="Move selected to Trash" onClick={() => void act({ kind: 'trash' })}><Trash2 className="size-4" /></IconBtn>
      <Menu>
        <MenuTrigger asChild><Btn size="sm" variant="ghost">Move to</Btn></MenuTrigger>
        <MenuContent align="end"><MoveItems ids={ids} kind="move" Item={MenuItem} /></MenuContent>
      </Menu>
      <Menu>
        <MenuTrigger asChild><Btn size="sm" variant="ghost">Tag</Btn></MenuTrigger>
        <MenuContent align="end"><TagItems ids={ids} has={tagged} Item={MenuItem} /></MenuContent>
      </Menu>
      <IconBtn label="Clear selection" onClick={() => set({ selected: [] })}><X className="size-4" /></IconBtn>
    </div>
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
  const group = useApp((s) => s.group)
  const filter = useApp((s) => s.filter)
  const HEIGHT = HEIGHTS[useApp((s) => s.density)]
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
  }, [view, account, query, filter, group])

  // Headings and rows, each with its place from the top.
  const items = useMemo(() => {
    const out: { at: number; row?: Row; heading?: string; members?: number[] }[] = []
    let at = 0
    let last: (typeof out)[number] | undefined
    const place = { accounts: accountNames() }
    for (const row of rows) {
      const name = group === 'none' ? '' : groupOf(row, group, place).name
      if (group !== 'none' && name !== last?.heading) {
        last = { at, heading: name, members: [] }
        out.push(last)
        at += HEADING
      }
      last?.members!.push(row.id)
      out.push({ at, row })
      at += HEIGHT
    }
    return { list: out, height: at + 8 }
  }, [rows, group, accounts, HEIGHT])
  // Keyboard movement keeps the cursor in sight.
  useEffect(() => {
    const el = scroller.current!
    const at = items.list.find((i) => i.row?.id === cursor)?.at
    if (at === undefined) return
    if (at < el.scrollTop) el.scrollTop = at
    else if (at + HEIGHT > el.scrollTop + el.clientHeight) el.scrollTop = at + HEIGHT - el.clientHeight
  }, [cursor, HEIGHT])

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
  const found = items.list.findIndex((i) => i.at + HEIGHT > top)
  const first = Math.max(0, found - 5)
  const visible = items.list.slice(first, first + Math.ceil(height / HEIGHT) + 12)
  const colors = new Map(accounts.map((a) => [a.id, a.color]))

  return (
    <section aria-label="Messages" className="sheet flex w-[clamp(320px,33vw,480px)] shrink-0 flex-col overflow-hidden">
      <ListHead local={local} />
      {selected.length > 0 && <SelectionBar />}
      <div ref={scroller} onScroll={scroll} role="listbox" aria-multiselectable aria-label="Conversations" className="relative min-h-0 flex-1 overflow-y-auto">
        {local ? (
          <LocalList />
        ) : (
          <div className="relative" style={{ height: items.height }}>
            {visible.map(({ at, row, heading, members }) =>
              row ? (
                <RowView key={row.id} row={row} top={at} height={HEIGHT} color={colors.get(row.account_id)} narrowed={account !== null || accounts.length < 2} />
              ) : (
                <div key={`group:${at}`} className="group/heading absolute inset-x-2 flex items-end gap-2 px-3 pb-1.5 text-[12px] text-text-3" style={{ top: at, height: HEADING }}>
                  <h3 className="truncate font-semibold text-text">{heading}</h3>
                  <span className="tabular-nums">{members!.length}</span>
                  <button type="button" aria-label={`Select all in ${heading}`} className="ml-auto flex shrink-0 items-center gap-1 rounded-md px-1 font-medium text-accent-ink opacity-0 hover:underline focus-visible:opacity-100 group-hover/heading:opacity-100" onClick={() => set({ selected: members! })}>
                    <ListChecks className="size-3.5" /> Select all
                  </button>
                </div>
              ),
            )}
          </div>
        )}
        {(local ? (view === 'drafts' ? !drafts : false) : !rows.length) && (
          <p className="absolute inset-x-6 top-24 text-center leading-relaxed text-text-3">{query ? 'Nothing matches your search' : filterQuery(filter) ? 'Nothing matches this filter' : view === 'inbox' ? 'All caught up' : 'Nothing here'}</p>
        )}
      </div>
    </section>
  )
}
