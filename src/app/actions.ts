// Everything a button, menu, key or event makes happen.
import { api, errorMessage, type Action, type Draft, type Row } from '../lib/ipc'
import { NO_FILTER, answer, arrange, emptyDraft, filterQuery, fromMailto, type Filter, type Group } from '../lib/mail'
import { fullDate } from '../lib/format'
import { define } from './commands'
import { get, set, toast } from './store'
import { applyTheme } from './theme'

/** Runs something and tells the person when it fails. */
export async function attempt<T>(work: () => Promise<T>): Promise<T | undefined> {
  try {
    return await work()
  } catch (e) {
    toast(errorMessage(e))
  }
}

export const isDark = () => document.documentElement.classList.contains('dark')

let listing = 0
/** Reads the list again. Only the newest request is applied. */
export async function reload() {
  const n = ++listing
  const { view, account, query, filter, limit } = get()
  const rows = view === 'outbox' || (view === 'drafts' && !query) ? [] : await attempt(() => api.list(view, account, query, filterQuery(filter), limit))
  if (n === listing && rows) set((s) => ({ rows: arrange(rows, s.group), selected: s.selected.filter((id) => rows.some((r) => r.id === id)) }))
}

export async function reloadAll() {
  // The list is asked for at the same time, so it isn't drawn a step after the sidebar.
  const [folders, tags, drafts, outbox] = await Promise.all([api.folders(), api.tags(), api.drafts(), api.outbox(), reload()])
  set({ folders, tags, drafts, outbox })
  const { open, rows, thread } = get()
  if (open === null) return
  // The conversation may have a new newest message.
  const head = thread[0]
  const row = rows.find((r) => r.id === open) ?? rows.find((r) => thread.some((h) => h.id === r.id))
  const next = await api.thread(row?.id ?? head?.id ?? open).catch(() => [])
  if (get().open === open) set({ thread: next, open: next.length ? (row?.id ?? open) : null })
}

export async function reloadAccounts() {
  const accounts = await api.accounts()
  set({ accounts })
  if (!accounts.length) set({ panel: 'add-account' })
  await reloadAll()
}

export async function reloadCalendars() {
  set({ calendars: await api.calendars() })
  set((s) => ({ calendarVersion: s.calendarVersion + 1 }))
}

export function show(view: string, account: number | null = null) {
  set({ mode: 'mail', view, account, query: '', selected: [], cursor: null, open: null, thread: [], limit: 300, rows: [], filter: NO_FILTER })
  void reload()
}

export function setFilter(change: Partial<Filter>) {
  set((s) => ({ filter: { ...s.filter, ...change }, selected: [], cursor: null, limit: 300 }))
  void reload()
}

export function setGroup(group: Group) {
  localStorage.setItem('simple-mail-group', group)
  set({ group })
  void reload()
}

export function search(query: string) {
  set({ query, selected: [], cursor: null, limit: 300 })
  if (get().view === 'outbox') set({ view: 'inbox' })
  void reload()
}

export async function openRow(id: number) {
  set({ cursor: id, open: id })
  const thread = await attempt(() => api.thread(id))
  if (!thread || get().open !== id) return
  set({ thread })
  if (thread.some((h) => h.unread)) {
    set((s) => ({ rows: s.rows.map((r) => (r.id === id ? { ...r, unread: false } : r)) }))
    await api.opened(id)
  }
}

export function move(step: number, extend = false) {
  const { rows, cursor, open, selected } = get()
  if (!rows.length) return
  const at = rows.findIndex((r) => r.id === cursor)
  const next = rows[at < 0 ? 0 : Math.min(rows.length - 1, Math.max(0, at + step))]!
  if (extend) set({ cursor: next.id, selected: [...new Set([...selected, ...(cursor === null ? [] : [cursor]), next.id])] })
  else if (open !== null) void openRow(next.id)
  else set({ cursor: next.id, selected: [] })
}

/** The conversations an action applies to: the selection, else the open or highlighted one. */
export function targets(): number[] {
  const { selected, open, cursor } = get()
  return selected.length ? selected : open !== null ? [open] : cursor !== null ? [cursor] : []
}

const done: Partial<Record<Action['kind'], string>> = {
  archive: 'Archived', trash: 'Moved to Trash', spam: 'Marked as spam', inbox: 'Moved to Inbox', move: 'Moved', label: 'Copied', snooze: 'Snoozed', delete: 'Deleted', tag: 'Tagged', untag: 'Removed the tag from',
}
const leaves: Action['kind'][] = ['archive', 'trash', 'spam', 'inbox', 'move', 'snooze', 'delete']

export async function act(action: Action, ids = targets()) {
  if (!ids.length) return
  const { rows, open, view } = get()
  if (leaves.includes(action.kind)) {
    // Off the screen at once; the database and the server follow.
    const gone = new Set(ids)
    const first = rows.findIndex((r) => gone.has(r.id))
    const left = rows.filter((r) => !gone.has(r.id))
    const next: Row | undefined = left[Math.min(Math.max(first, 0), left.length - 1)]
    set({ rows: left, selected: [], cursor: next?.id ?? null })
    if (open !== null && gone.has(open)) {
      if (next) void openRow(next.id)
      else set({ open: null, thread: [] })
    }
  } else {
    const flag = action.kind === 'read' ? { unread: !action.on } : action.kind === 'star' ? { flagged: action.on } : {}
    set({ rows: rows.map((r) => (ids.includes(r.id) ? { ...r, ...flag } : r)), selected: [] })
  }
  const count = await attempt(() => api.act(ids, action))
  const verb = done[action.kind]
  if (count && verb) {
    const what = ids.length > 1 ? `${ids.length} conversations` : 'conversation'
    toast(`${verb} ${what}`, action.kind === 'delete' && (view === 'trash' || view === 'spam') ? undefined : { label: 'Undo', run: undo })
  }
}

export async function undo() {
  if ((await attempt(() => api.undo())) === false) toast('Nothing to undo')
}

export function compose(draft?: Draft) {
  const { accounts, account, composing } = get()
  if (composing) return
  const from = accounts.find((a) => a.id === account) ?? accounts[0]
  if (!from) return set({ panel: 'add-account' })
  set({ composing: draft ?? emptyDraft(from.id) })
}

export function composeLink(link: string) {
  const { accounts, account } = get()
  const from = account ?? accounts[0]?.id
  if (from !== undefined) compose(fromMailto(link, from))
}

export async function reply(kind: 'reply' | 'all' | 'forward', id?: number) {
  const { thread, accounts } = get()
  const head = thread.find((h) => h.id === id) ?? thread[thread.length - 1]
  const account = accounts.find((a) => a.id === head?.account_id)
  if (!head || !account) return
  await attempt(async () => {
    const { body } = await api.message(head.id, false, false, imageProxy())
    const draft = answer(kind, head, body, account, fullDate(head.date))
    if (kind === 'forward') draft.attachments = await api.forwarded(head.id)
    compose(draft)
  })
}

export const imageProxy = () => (navigator.userAgent.includes('Windows') ? 'http://sm.localhost/img?u=' : 'sm://localhost/img?u=')

export const inThreadRole = (role: string) => get().thread.some((h) => h.role === role)

const mail = () => get().mode === 'mail' && get().accounts.length > 0
const chosen = () => mail() && targets().length > 0

export function defineCommands() {
  define(
    { id: 'compose', label: 'New message', keys: 'c', alt: 'Mod-n', run: () => compose() },
    { id: 'search', label: 'Search mail', keys: '/', alt: 'Mod-f', run: () => (set({ mode: 'mail' }), document.getElementById('search')?.focus()) },
    { id: 'palette', label: 'Command palette', keys: 'Mod-k', global: true, run: () => set({ panel: 'palette' }) },
    { id: 'refresh', label: 'Check for mail', keys: 'F5', alt: 'Mod-r', global: true, run: () => (void api.refresh(), void api.syncCalendars()) },
    { id: 'next', label: 'Next conversation', keys: 'j', alt: 'ArrowDown', when: mail, run: () => move(1) },
    { id: 'previous', label: 'Previous conversation', keys: 'k', alt: 'ArrowUp', when: mail, run: () => move(-1) },
    { id: 'extend-down', label: 'Select downwards', keys: 'Shift-ArrowDown', when: mail, run: () => move(1, true) },
    { id: 'extend-up', label: 'Select upwards', keys: 'Shift-ArrowUp', when: mail, run: () => move(-1, true) },
    { id: 'open', label: 'Open conversation', keys: 'o', alt: 'ArrowRight', when: () => mail() && get().cursor !== null, run: () => openRow(get().cursor!) },
    { id: 'close', label: 'Back to the list', keys: 'Escape', alt: 'ArrowLeft', when: mail, run: () => set({ open: null, thread: [], selected: [] }) },
    { id: 'select', label: 'Select conversation', keys: 'x', when: () => mail() && get().cursor !== null, run: () => set((s) => ({ selected: s.selected.includes(s.cursor!) ? s.selected.filter((i) => i !== s.cursor) : [...s.selected, s.cursor!] })) },
    { id: 'select-all', label: 'Select all', keys: 'Mod-a', when: mail, run: () => set((s) => ({ selected: s.rows.map((r) => r.id) })) },
    { id: 'archive', label: 'Archive', keys: 'e', when: chosen, run: () => act({ kind: 'archive' }) },
    { id: 'trash', label: 'Move to Trash', keys: 'Delete', alt: 'Shift-#', when: chosen, run: () => act({ kind: get().view === 'trash' ? 'delete' : 'trash' }) },
    { id: 'spam', label: 'Mark as spam', keys: 'Shift-!', when: chosen, run: () => act({ kind: 'spam' }) },
    { id: 'inbox', label: 'Move to Inbox', keys: 'Shift-i', when: chosen, run: () => act({ kind: 'inbox' }) },
    { id: 'star', label: 'Star or unstar', keys: 's', when: chosen, run: () => act({ kind: 'star', on: !get().rows.find((r) => r.id === targets()[0])?.flagged }) },
    { id: 'read', label: 'Mark as read', keys: 'Shift-u', when: chosen, run: () => act({ kind: 'read', on: true }) },
    { id: 'unread', label: 'Mark as unread', keys: 'u', when: chosen, run: () => act({ kind: 'read', on: false }) },
    { id: 'snooze', label: 'Snooze until tomorrow', keys: 'h', when: chosen, run: () => act({ kind: 'snooze', until: tomorrow() }) },
    { id: 'undo', label: 'Undo', keys: 'z', alt: 'Mod-z', run: undo },
    { id: 'reply', label: 'Reply', keys: 'r', when: () => mail() && get().thread.length > 0, run: () => reply('reply') },
    { id: 'reply-all', label: 'Reply to all', keys: 'a', when: () => mail() && get().thread.length > 0, run: () => reply('all') },
    { id: 'forward', label: 'Forward', keys: 'f', when: () => mail() && get().thread.length > 0, run: () => reply('forward') },
    { id: 'go-inbox', label: 'Go to Inbox', keys: 'Mod-1', run: () => show('inbox') },
    { id: 'go-calendar', label: 'Go to Calendar', keys: 'Mod-2', run: () => set({ mode: 'calendar' }) },
    { id: 'go-starred', label: 'Go to Starred', run: () => show('starred') },
    { id: 'go-snoozed', label: 'Go to Snoozed', run: () => show('snoozed') },
    { id: 'go-sent', label: 'Go to Sent', run: () => show('sent') },
    { id: 'go-drafts', label: 'Go to Drafts', run: () => show('drafts') },
    { id: 'go-archive', label: 'Go to Archive', run: () => show('archive') },
    { id: 'go-trash', label: 'Go to Trash', run: () => show('trash') },
    { id: 'rules', label: 'Rules and suggestions', run: () => set({ panel: 'rules' }) },
    { id: 'settings', label: 'Settings', keys: 'Mod-,', global: true, run: () => set({ panel: 'settings' }) },
    { id: 'add-account', label: 'Add an account', run: () => set({ panel: 'add-account' }) },
    { id: 'shortcuts', label: 'Keyboard shortcuts', keys: 'Shift-?', run: () => set({ panel: 'shortcuts' }) },
    { id: 'theme', label: 'Switch light or dark', run: () => applyTheme(isDark() ? 'light' : 'dark') },
    { id: 'quit', label: 'Quit Simple Mail', keys: 'Mod-q', global: true, run: () => api.quit() },
  )
}

/** Eight in the morning, `days` from now. */
export function morning(days: number, now = new Date()): number {
  const d = new Date(now)
  d.setDate(d.getDate() + days)
  d.setHours(8, 0, 0, 0)
  return Math.floor(d.getTime() / 1000)
}
export const tomorrow = () => morning(1)
export const nextMonday = (now = new Date()) => morning(((8 - now.getDay()) % 7) || 7, now)

export async function startUpdate(automatic: boolean) {
  try {
    const update = await api.updateCheck(automatic)
    if (!update) return
    set({ update })
    if (update.state === 'restart') toast(`Simple Mail ${update.version} is installed. Restart to use it.`)
    else if (!automatic && update.state === 'none') toast('Simple Mail is up to date')
  } catch (e) {
    if (!automatic) toast(errorMessage(e))
  }
}
