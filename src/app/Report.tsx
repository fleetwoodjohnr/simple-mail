// What came in, what matters in it and why. Everything here is worked out on this computer.
import { useEffect, useState, type ReactNode } from 'react'
import { Archive, Reply } from 'lucide-react'
import { api, type Item } from '../lib/ipc'
import { fullDate, when } from '../lib/format'
import { type Filter } from '../lib/mail'
import { Avatar, Btn, IconBtn, Menu, MenuContent, MenuItem, MenuTrigger, Segmented } from '../ui'
import { act, attempt, openRow, reply, setFilter, show, unsubscribe } from './actions'
import { AccountPick, senderRule } from './Rules'
import { set, toast, useApp } from './store'

const PERIOD = { '1': 'the last 24 hours', '7': 'the last 7 days', '30': 'the last 30 days', '': 'your inbox' } as const
type Period = keyof typeof PERIOD
/** As many as the report reads (REPORTED in insight.rs). */
const MOST = 2000
const FIRST = 8

const conversations = (n: number) => (n === 1 ? '1 conversation' : `${n.toLocaleString()} conversations`)
const archive = (ids: number[]) => {
  // Nothing is open here, so the list behind must not open (and mark as read) the next one.
  set({ open: null, thread: [] })
  void act({ kind: 'archive' }, ids)
}

/** Shows a few, and the rest when asked. */
function Some<T>({ items, children }: { items: T[]; children: (item: T) => ReactNode }) {
  const [all, setAll] = useState(false)
  return (
    <>
      <ul className="divide-y divide-border">{(all ? items : items.slice(0, FIRST)).map(children)}</ul>
      {items.length > FIRST && <Btn size="sm" variant="ghost" className="mt-1" onClick={() => setAll(!all)}>{all ? 'Show fewer' : `Show all ${items.length.toLocaleString()}`}</Btn>}
    </>
  )
}

function Conversation({ item, open }: { item: Item; open: (id: number) => Promise<void> }) {
  const judge = (important: boolean | null, said: string) => () => void attempt(async () => (await api.setImportance(item.from_addr, important), toast(said)))
  return (
    <li className="flex gap-3.5 py-4">
      <Avatar name={item.from_name} addr={item.from_addr} />
      <div className="min-w-0 flex-1">
        <button className="block w-full text-left" onClick={() => void open(item.id)}>
          <span className="flex items-baseline gap-2">
            <span className="min-w-0 truncate font-semibold">{item.from_name || item.from_addr}</span>
            <span className="shrink-0 text-[12px] text-text-3" title={fullDate(item.date)}>{when(item.date)}</span>
          </span>
          <span className="block truncate text-[14px] font-medium">{item.subject || '(no subject)'}</span>
          <span className="mt-0.5 line-clamp-2 leading-relaxed text-text-2">{item.summary}</span>
        </button>
        {item.reasons.length > 0 && <p className="mt-1.5 text-[12px] text-text-3">Why: {item.reasons.join(', ')}</p>}
      </div>
      <div className="flex shrink-0 items-start gap-1">
        <Btn size="sm" onClick={() => void open(item.id).then(() => reply('reply', item.id))}><Reply className="size-3.5" /> Reply</Btn>
        <IconBtn label="Archive" className="!h-7" onClick={() => archive([item.id])}><Archive className="size-4" /></IconBtn>
        <Menu>
          <MenuTrigger asChild><Btn size="sm" variant="ghost">Importance</Btn></MenuTrigger>
          <MenuContent align="end">
            <MenuItem onSelect={judge(true, `Mail from ${item.from_addr} is now always important`)}>Always important</MenuItem>
            <MenuItem onSelect={judge(false, `Mail from ${item.from_addr} can now always wait`)}>Never important</MenuItem>
            <MenuItem onSelect={judge(null, 'Rated from your habits again')}>Decide from my habits</MenuItem>
          </MenuContent>
        </Menu>
      </div>
    </li>
  )
}

/** Conversations by who sent them, the fullest first. */
function bySender(items: Item[]): Item[][] {
  const groups = new Map<string, Item[]>()
  for (const item of items) groups.set(item.from_addr.toLowerCase(), [...(groups.get(item.from_addr.toLowerCase()) ?? []), item])
  return [...groups.values()].sort((a, b) => b.length - a.length)
}

function Sender({ items, open }: { items: Item[]; open: (id: number) => Promise<void> }) {
  const [first] = items as [Item]
  const unread = items.filter((i) => i.unread).length
  const list = items.find((i) => i.unsubscribe)
  return (
    <li className="flex items-center gap-3.5 py-3">
      <Avatar name={first.from_name} addr={first.from_addr} size={30} />
      <button className="min-w-0 flex-1 text-left" title="Open the newest" onClick={() => void open(first.id)}>
        <span className="block truncate"><span className="font-semibold">{first.from_name || first.from_addr}</span><span className="text-text-2">: {conversations(items.length)}, {unread === items.length ? 'none opened' : unread ? `${unread} unread` : 'all read'}</span></span>
        <span className="block truncate text-[12px] text-text-3">{[...new Set(items.map((i) => i.subject || '(no subject)'))].slice(0, 3).join('; ')}</span>
      </button>
      {list && <Btn size="sm" variant="ghost" onClick={() => void unsubscribe(list.id)}>Unsubscribe</Btn>}
      <Btn size="sm" variant="ghost" onClick={() => set({ editing: senderRule(first.from_addr) })}>Make a rule</Btn>
      <Btn size="sm" onClick={() => archive(items.map((i) => i.id))}>{items.length > 1 ? 'Archive all' : 'Archive'}</Btn>
    </li>
  )
}

function Part({ title, note, children }: { title: string; note?: string; children: ReactNode }) {
  return (
    <section aria-label={title} className="mt-9">
      <h2 className="text-[17px] font-semibold tracking-[-0.015em]">{title}</h2>
      {note && <p className="text-text-3">{note}</p>}
      {children}
    </section>
  )
}

export function Report() {
  const version = useApp((s) => s.mailVersion)
  const [period, setPeriod] = useState<Period>('7')
  const [account, setAccount] = useState<number | null>(null)
  const [items, setItems] = useState<Item[]>()
  useEffect(() => {
    let current = true
    void attempt(() => api.report(account, period ? Number(period) : null)).then((found) => current && found && setItems(found))
    return () => void (current = false)
  }, [version, period, account])

  const open = (id: number) => (show('inbox', account), openRow(id))
  const list = (filter: Partial<Filter>) => (show('inbox', account), setFilter({ ...filter, newer: period }))
  const waiting = items?.filter((i) => i.waiting) ?? []
  const important = items?.filter((i) => i.level === 2) ?? []
  const low = items?.filter((i) => i.level === 0 && !i.waiting) ?? []
  const rest = items?.filter((i) => i.level === 1 && !i.waiting) ?? []
  const figures = items && ([
    ['Important', important.length, { importance: 'important' }],
    ['Waiting for your reply', waiting.length, { waiting: true }],
    ['Unread', items.filter((i) => i.unread).length, { read: 'unread' }],
    ['Can wait', items.filter((i) => i.level === 0).length, { importance: 'low' }],
  ] as [string, number, Partial<Filter>][])
  const need = new Set([...important, ...waiting]).size

  return (
    <section aria-label="Inbox report" className="sheet min-w-0 flex-1 overflow-y-auto">
      <div className="mx-auto max-w-[860px] px-8 pb-12 pt-7">
        <div className="flex flex-wrap items-center gap-3">
          <Segmented label="Period" value={period} onChange={setPeriod} options={[{ value: '1', label: '24 hours' }, { value: '7', label: '7 days' }, { value: '30', label: '30 days' }, { value: '', label: 'Everything' }]} />
          <AccountPick value={account} onChange={setAccount} />
        </div>
        {!items || !figures ? (
          <p role="status" className="mt-8 text-text-3">Reading your inbox…</p>
        ) : (
          <>
            <h1 className="mt-6 max-w-[24em] text-[26px] font-semibold leading-[1.25] tracking-[-0.025em]">
              {!items.length ? `Nothing in the inbox from ${period ? PERIOD[period] : 'anyone'}.` : need ? `${conversations(need)} ${need === 1 ? 'needs' : 'need'} your attention, out of ${items.length.toLocaleString()} in ${PERIOD[period]}.` : `Nothing needs you right now. ${conversations(items.length)} in ${PERIOD[period]}.`}
            </h1>
            {items.length >= MOST && <p className="mt-1 text-text-3">This covers the newest {MOST.toLocaleString()} conversations.</p>}
            <div className="mt-6 grid grid-cols-2 gap-x-6 gap-y-3 sm:grid-cols-4">
              {figures.map(([label, n, filter]) => (
                <button key={label} onClick={() => list(filter)} title="Show these in the list" className="group border-t-2 border-border pt-2.5 text-left hover:border-accent">
                  <span className="block text-[24px] font-semibold leading-tight tracking-[-0.02em]">{n.toLocaleString()}</span>
                  <span className="text-text-2 group-hover:text-accent-ink">{label}</span>
                </button>
              ))}
            </div>
            {waiting.length > 0 && <Part title="Waiting for your reply" note="They wrote last, and you have not answered."><Some items={waiting}>{(i) => <Conversation key={i.id} item={i} open={open} />}</Some></Part>}
            {important.some((i) => !i.waiting) && <Part title="Important"><Some items={important.filter((i) => !i.waiting)}>{(i) => <Conversation key={i.id} item={i} open={open} />}</Some></Part>}
            {rest.length > 0 && <Part title="Everything else"><Some items={bySender(rest)}>{(g) => <Sender key={g[0]!.from_addr} items={g} open={open} />}</Some></Part>}
            {low.length > 0 && <Part title="Can wait" note="Newsletters, notifications and senders you rarely open."><Some items={bySender(low)}>{(g) => <Sender key={g[0]!.from_addr} items={g} open={open} />}</Some></Part>}
          </>
        )}
      </div>
    </section>
  )
}
