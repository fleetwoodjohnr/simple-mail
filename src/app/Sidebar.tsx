import { Archive, Ban, Bookmark, ChevronRight, Clock, File, Filter, Folder, FolderPlus, Inbox, Mails, Newspaper, Plus, Send, SendHorizontal, SquarePen, Star, Trash2, TriangleAlert } from 'lucide-react'
import type { LucideIcon } from 'lucide-react'
import { useMemo, useState, type ReactNode } from 'react'
import { Btn, CtxContent, CtxItem, CtxMenu, CtxSep, CtxSub, CtxTrigger, IconBtn, cx } from '../ui'
import { act, attempt, deleteView, newView, openView, reloadAll, saveView, show } from './actions'
import { ACCENTS } from './accents'
import { runCommand } from './commands'
import { set, useApp } from './store'
import { CalendarSidebar } from './CalendarView'
import { api } from '../lib/ipc'
import { filterQuery, readViews, type View } from '../lib/mail'
import { filingRule } from './Dialogs'

function Item({ icon: Icon, label, on, count, onClick, onDrop, color }: { icon?: LucideIcon; label: string; on: boolean; count?: number; onClick: () => void; onDrop?: (ids: number[]) => void; color?: string }) {
  const [over, setOver] = useState(false)
  return (
    <button
      onClick={onClick}
      aria-current={on}
      onDragOver={(e) => onDrop && e.dataTransfer.types.includes('text/x-rows') && (e.preventDefault(), setOver(true))}
      onDragLeave={() => setOver(false)}
      onDrop={(e) => {
        setOver(false)
        const ids = e.dataTransfer.getData('text/x-rows')
        if (ids) onDrop?.(JSON.parse(ids) as number[])
      }}
      className={cx(
        'flex h-[34px] w-full shrink-0 items-center gap-3 rounded-[10px] px-3 text-left transition-colors',
        on ? 'bg-panel font-semibold text-text shadow-[var(--shadow-panel)]' : 'text-text-2 hover:bg-hover hover:text-text',
        over && 'ring-2 ring-accent'
      )}
    >
      {Icon ? <Icon className={cx('size-4 shrink-0', on && 'text-accent-ink')} /> : <span className="mx-1 size-2 shrink-0 rounded-full" style={{ background: color }} />}
      <span className="min-w-0 flex-1 truncate">{label}</span>
      {!!count && <span className={cx('text-[12px] tabular-nums', on ? 'text-accent-ink' : 'text-text-3')}>{count.toLocaleString()}</span>}
    </button>
  )
}

const CLOSED = 'simple-mail-closed-sections'
const closedSections = () => (localStorage.getItem(CLOSED) ?? '').split(',').filter(Boolean)

/** A part of the sidebar that can be folded away, and stays that way. */
function Section({ id, title, add, children }: { id: string; title: string; add?: { label: string; run: () => void }; children: ReactNode }) {
  const [open, setOpen] = useState(() => !closedSections().includes(id))
  const toggle = () => {
    localStorage.setItem(CLOSED, [...closedSections().filter((s) => s !== id), ...(open ? [id] : [])].join(','))
    setOpen(!open)
  }
  return (
    <section className="mt-4 flex flex-col gap-px">
      <div className="flex h-7 items-center pr-1">
        <button aria-expanded={open} onClick={toggle} className="flex min-w-0 flex-1 items-center gap-1 rounded-md px-3 text-left text-[12px] font-medium text-text-3 hover:text-text">
          <h2 className="truncate">{title}</h2>
          <ChevronRight className={cx('size-3 transition-transform', open && 'rotate-90')} />
        </button>
        {add && (
          <IconBtn label={add.label} size="sm" onClick={add.run}>
            <Plus className="size-3.5" />
          </IconBtn>
        )}
      </div>
      {open && children}
    </section>
  )
}

export function Sidebar() {
  const accounts = useApp((s) => s.accounts)
  const folders = useApp((s) => s.folders)
  const view = useApp((s) => s.view)
  const account = useApp((s) => s.account)
  const drafts = useApp((s) => s.drafts.length)
  const outbox = useApp((s) => s.outbox)
  const status = useApp((s) => s.status)
  const mode = useApp((s) => s.mode)
  const keyring = useApp((s) => s.keyring)
  const tags = useApp((s) => s.tags)
  const saved = useApp((s) => s.savedView)
  const stored = useApp((s) => s.settings?.views)
  const views = useMemo(() => readViews(stored), [stored])

  if (mode === 'calendar') return <CalendarSidebar />

  const unread = (role: string, of: number | null = null) => folders.filter((f) => f.role === role && (of === null || f.account_id === of)).reduce((n, f) => n + f.unread, 0)
  const on = (v: string, a: number | null = null) => mode === 'mail' && !saved && view === v && account === a
  const drop = (kind: 'archive' | 'trash' | 'spam' | 'inbox') => (ids: number[]) => void act({ kind }, ids)
  // Only a plain inbox has a number that is known without reading the list.
  const viewCount = (v: View) => (v.view === 'inbox' && !v.query && ['', 'is:unread'].includes(filterQuery(v.filter)) ? unread('inbox', v.account) : 0)

  return (
    <nav aria-label="Folders" className="flex w-60 shrink-0 flex-col overflow-y-auto px-2 pb-3">
      <Btn variant="primary" size="lg" className="mx-1 mb-3 mt-1 !text-[13.5px]" onClick={() => void runCommand('compose')}>
        <SquarePen className="size-4" /> New message
      </Btn>
      <div className="flex flex-col gap-px">
        <Item icon={Inbox} label="Inbox" on={on('inbox')} count={unread('inbox')} onClick={() => show('inbox')} onDrop={drop('inbox')} />
        <Item icon={Newspaper} label="Inbox report" on={mode === 'report'} onClick={() => set({ mode: 'report' })} />
        <Item icon={Filter} label="Rules" on={mode === 'rules'} onClick={() => set({ mode: 'rules' })} />
      </div>

      <Section id="views" title="Views" add={{ label: 'New view', run: () => set({ dialog: { kind: 'view', view: newView(), isNew: true } }) }}>
        {views.map((v) => (
          <CtxMenu key={v.id}>
            <CtxTrigger asChild>
              <div>
                <Item icon={v.account === null || v.view !== 'inbox' || filterQuery(v.filter) || v.query ? Bookmark : undefined} color={accounts.find((a) => a.id === v.account)?.color} label={v.name} on={mode === 'mail' && saved === v.id} count={viewCount(v)} onClick={() => openView(v)} />
              </div>
            </CtxTrigger>
            <CtxContent>
              <CtxItem onSelect={() => set({ dialog: { kind: 'view', view: v, isNew: false } })}>Edit…</CtxItem>
              <CtxItem onSelect={() => set({ dialog: { kind: 'rename-view', view: v } })}>Rename…</CtxItem>
              <CtxItem onSelect={() => void saveView({ ...v, start: !v.start })}>{v.start ? 'Don’t open at start' : 'Open at start'}</CtxItem>
              <CtxSep />
              <CtxItem onSelect={() => void deleteView(v)}>Delete</CtxItem>
            </CtxContent>
          </CtxMenu>
        ))}
        {!views.length && <p className="px-3 py-1 text-[12px] leading-snug text-text-3">Filter a list, then save it here.</p>}
      </Section>

      <Section id="mailboxes" title="Mailboxes">
        <Item icon={Mails} label="All mail" on={on('all')} onClick={() => show('all')} />
        <Item icon={Star} label="Starred" on={on('starred')} onClick={() => show('starred')} />
        <Item icon={Clock} label="Snoozed" on={on('snoozed')} onClick={() => show('snoozed')} />
        <Item icon={Send} label="Sent" on={on('sent')} onClick={() => show('sent')} />
        <Item icon={File} label="Drafts" on={on('drafts')} count={drafts} onClick={() => show('drafts')} />
        {outbox.length > 0 && <Item icon={outbox.some((o) => o.error) ? TriangleAlert : SendHorizontal} label="Outbox" on={on('outbox')} count={outbox.length} onClick={() => show('outbox')} />}
        <Item icon={Archive} label="Archive" on={on('archive')} onClick={() => show('archive')} onDrop={drop('archive')} />
        <Item icon={Ban} label="Spam" on={on('spam')} onClick={() => show('spam')} onDrop={drop('spam')} />
        <Item icon={Trash2} label="Trash" on={on('trash')} onClick={() => show('trash')} onDrop={drop('trash')} />
      </Section>

      <Section id="accounts" title="Accounts and folders" add={{ label: 'Add an account', run: () => set({ panel: 'add-account' }) }}>
        {accounts.map((a) => (
          <div key={a.id} className="flex flex-col gap-px">
            <CtxMenu>
              <CtxTrigger asChild>
                <div>
                  <Item color={a.color} label={a.email} on={on('inbox', a.id)} count={unread('inbox', a.id)} onClick={() => show('inbox', a.id)} />
                </div>
              </CtxTrigger>
              <CtxContent>
                <CtxItem onSelect={() => set({ dialog: { kind: 'new-folder', account: a } })}>New folder…</CtxItem>
                <CtxItem onSelect={() => void api.refresh()}>Check for mail</CtxItem>
                <CtxItem onSelect={() => set({ panel: 'settings', settingsTab: 'accounts' })}>Account settings</CtxItem>
              </CtxContent>
            </CtxMenu>
            {status[a.id]?.state === 'error' && <p className="px-3 pb-1 text-[11.5px] leading-snug text-danger">{status[a.id]!.error}</p>}
            {(account === a.id || accounts.length === 1) && (
              <div className="flex flex-col gap-px pl-3">
                {folders
                  .filter((f) => f.account_id === a.id && !['inbox', 'sent', 'drafts', 'trash', 'spam', 'archive', 'all'].includes(f.role))
                  .map((f) => (
                    <CtxMenu key={f.id}>
                      <CtxTrigger asChild>
                        <div>
                          <Item icon={Folder} label={f.label} on={on(`folder:${f.id}`, a.id)} count={f.unread} onClick={() => show(`folder:${f.id}`, a.id)} onDrop={(ids) => void act({ kind: 'move', folder: f.id }, ids)} />
                        </div>
                      </CtxTrigger>
                      <CtxContent>
                        <CtxItem onSelect={() => set({ editing: filingRule(a.id, f.label) })}>File mail here with a rule…</CtxItem>
                        <CtxSep />
                        <CtxItem onSelect={() => set({ dialog: { kind: 'rename-folder', folder: f } })}>Rename…</CtxItem>
                        <CtxItem onSelect={() => set({ dialog: { kind: 'delete-folder', folder: f } })}>Delete…</CtxItem>
                      </CtxContent>
                    </CtxMenu>
                  ))}
                <Item icon={FolderPlus} label="New folder" on={false} onClick={() => set({ dialog: { kind: 'new-folder', account: a } })} />
              </div>
            )}
          </div>
        ))}
      </Section>

      <Section id="tags" title="Tags" add={{ label: 'New tag', run: () => set({ dialog: { kind: 'new-tag' } }) }}>
        {tags.map((t) => (
          <CtxMenu key={t.name}>
            <CtxTrigger asChild>
              <div>
                <Item color={t.color} label={t.name} on={on(`tag:${t.name}`)} onClick={() => show(`tag:${t.name}`)} onDrop={(ids) => void act({ kind: 'tag', tag: t.name }, ids)} />
              </div>
            </CtxTrigger>
            <CtxContent>
              <CtxItem onSelect={() => set({ dialog: { kind: 'rename-tag', tag: t.name } })}>Rename…</CtxItem>
              <CtxSub label="Colour">
                {ACCENTS.map((c) => (
                  <CtxItem key={c.id} icon={<span className="size-3 rounded-full" style={{ background: c.color }} />} onSelect={() => void attempt(async () => (await api.setTagColor(t.name, c.color), await reloadAll()))}>
                    {c.label}
                  </CtxItem>
                ))}
              </CtxSub>
              <CtxItem onSelect={() => set({ dialog: { kind: 'delete-tag', tag: t.name } })}>Delete…</CtxItem>
            </CtxContent>
          </CtxMenu>
        ))}
      </Section>
      <div className="flex-1" />
      {!keyring && (
        <p className="mx-1 mt-4 rounded-[10px] bg-hover p-2.5 text-[11.5px] leading-snug text-text-2">
          No system keyring was found, so the key to your mail is kept in a file only you can read.
        </p>
      )}
    </nav>
  )
}
