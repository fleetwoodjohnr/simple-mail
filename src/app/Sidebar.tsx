import { Archive, Ban, Clock, File, Filter, Folder, FolderPlus, Inbox, MailOpen, Plus, Send, SendHorizontal, Star, Trash2, TriangleAlert } from 'lucide-react'
import type { LucideIcon } from 'lucide-react'
import { CtxContent, CtxItem, CtxMenu, CtxSep, CtxSub, CtxTrigger, IconBtn, cx } from '../ui'
import { show, act, attempt, reloadAll } from './actions'
import { ACCENTS } from './accents'
import { set, useApp } from './store'
import { CalendarSidebar } from './CalendarView'
import { api } from '../lib/ipc'
import { filingRule } from './Dialogs'

function Item({ icon: Icon, label, on, count, onClick, onDrop, color }: { icon?: LucideIcon; label: string; on: boolean; count?: number; onClick: () => void; onDrop?: (ids: number[]) => void; color?: string }) {
  return (
    <button
      onClick={onClick}
      aria-current={on}
      onDragOver={(e) => onDrop && e.dataTransfer.types.includes('text/x-rows') && e.preventDefault()}
      onDrop={(e) => {
        const ids = e.dataTransfer.getData('text/x-rows')
        if (ids) onDrop?.(JSON.parse(ids) as number[])
      }}
      className={cx('flex h-8 w-full shrink-0 items-center gap-2.5 rounded-lg px-2.5 text-left', on ? 'bg-accent-soft font-semibold text-accent-ink' : 'text-text-2 hover:bg-hover hover:text-text')}
    >
      {Icon ? <Icon className="size-4 shrink-0" /> : <span className="mx-1 size-2 shrink-0 rounded-full" style={{ background: color }} />}
      <span className="min-w-0 flex-1 truncate">{label}</span>
      {!!count && <span className="text-[11.5px] tabular-nums">{count}</span>}
    </button>
  )
}

const Heading = ({ children }: { children: string }) => <h2 className="px-2.5 pb-1 pt-4 text-[11px] font-semibold uppercase tracking-wide text-text-3">{children}</h2>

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

  const unread = (role: string, of: number | null = null) => folders.filter((f) => f.role === role && (of === null || f.account_id === of)).reduce((n, f) => n + f.unread, 0)
  const on = (v: string, a: number | null = null) => view === v && account === a
  const drop = (kind: 'archive' | 'trash' | 'spam' | 'inbox') => (ids: number[]) => void act({ kind }, ids)

  if (mode === 'calendar') return <CalendarSidebar />

  return (
    <nav aria-label="Folders" className="flex w-56 shrink-0 flex-col overflow-y-auto border-r border-border bg-panel-2 px-2 pb-3 pt-2">
      <Item icon={Inbox} label="Inbox" on={on('inbox')} count={unread('inbox')} onClick={() => show('inbox')} onDrop={drop('inbox')} />
      <Item icon={MailOpen} label="Unread" on={on('unread')} onClick={() => show('unread')} />
      <Item icon={Star} label="Starred" on={on('starred')} onClick={() => show('starred')} />
      <Item icon={Clock} label="Snoozed" on={on('snoozed')} onClick={() => show('snoozed')} />
      <Item icon={Send} label="Sent" on={on('sent')} onClick={() => show('sent')} />
      <Item icon={File} label="Drafts" on={on('drafts')} count={drafts} onClick={() => show('drafts')} />
      {outbox.length > 0 && <Item icon={outbox.some((o) => o.error) ? TriangleAlert : SendHorizontal} label="Outbox" on={on('outbox')} count={outbox.length} onClick={() => show('outbox')} />}
      <Item icon={Archive} label="Archive" on={on('archive')} onClick={() => show('archive')} onDrop={drop('archive')} />
      <Item icon={Ban} label="Spam" on={on('spam')} onClick={() => show('spam')} onDrop={drop('spam')} />
      <Item icon={Trash2} label="Trash" on={on('trash')} onClick={() => show('trash')} onDrop={drop('trash')} />
      {/* Kept away from the bottom corner, where notices appear. */}
      <Item icon={Filter} label="Rules" on={false} onClick={() => set({ panel: 'rules' })} />

      <div className="flex items-end justify-between">
        <Heading>Accounts</Heading>
        <IconBtn label="Add an account" size="sm" onClick={() => set({ panel: 'add-account' })}>
          <Plus className="size-3.5" />
        </IconBtn>
      </div>
      {accounts.map((a) => (
        <div key={a.id}>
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
          {status[a.id]?.state === 'error' && <p className="px-2.5 pb-1 text-[11.5px] leading-snug text-danger">{status[a.id]!.error}</p>}
          {(account === a.id || accounts.length === 1) && (
            <div className="flex flex-col pl-3">
              {folders
                .filter((f) => f.account_id === a.id && !['inbox', 'sent', 'drafts', 'trash', 'spam', 'archive', 'all'].includes(f.role))
                .map((f) => (
                  <CtxMenu key={f.id}>
                    <CtxTrigger asChild>
                      <div>
                        <Item icon={Folder} label={f.label} on={view === `folder:${f.id}`} count={f.unread} onClick={() => show(`folder:${f.id}`, a.id)} onDrop={(ids) => void act({ kind: 'move', folder: f.id }, ids)} />
                      </div>
                    </CtxTrigger>
                    <CtxContent>
                      <CtxItem onSelect={() => set({ panel: 'rules', editing: filingRule(a.id, f.label) })}>File mail here with a rule…</CtxItem>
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

      <div className="flex items-end justify-between">
        <Heading>Tags</Heading>
        <IconBtn label="New tag" size="sm" onClick={() => set({ dialog: { kind: 'new-tag' } })}>
          <Plus className="size-3.5" />
        </IconBtn>
      </div>
      {tags.map((t) => (
        <CtxMenu key={t.name}>
          <CtxTrigger asChild>
            <div>
              <Item color={t.color} label={t.name} on={view === `tag:${t.name}`} onClick={() => show(`tag:${t.name}`)} onDrop={(ids) => void act({ kind: 'tag', tag: t.name }, ids)} />
            </div>
          </CtxTrigger>
          <CtxContent>
            <CtxItem onSelect={() => set({ dialog: { kind: 'rename-tag', tag: t.name } })}>Rename…</CtxItem>
            <CtxSub label="Colour">
              {ACCENTS.map((c) => (
                <CtxItem key={c.id} icon={<span className="size-3 rounded-full" style={{ background: c.color }} />} onSelect={() => void attempt(async () => (await api.setTagColor(t.name, c.color), await reloadAll()))}>
                  {c.id[0].toUpperCase() + c.id.slice(1)}
                </CtxItem>
              ))}
            </CtxSub>
            <CtxItem onSelect={() => set({ dialog: { kind: 'delete-tag', tag: t.name } })}>Delete…</CtxItem>
          </CtxContent>
        </CtxMenu>
      ))}
      <div className="flex-1" />
      {!keyring && (
        <p className="mb-2 rounded-lg border border-border p-2 text-[11.5px] leading-snug text-text-2">
          No system keyring was found, so the key to your mail is kept in a file only you can read.
        </p>
      )}
    </nav>
  )
}
