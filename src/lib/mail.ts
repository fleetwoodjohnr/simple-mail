// The text rules of mail that the window decides itself.
import type { Account, Draft, Head, Body, Row } from './ipc'

export const emptyDraft = (account_id: number): Draft => ({
  id: null, account_id, to: '', cc: '', bcc: '', subject: '', html: '', text: '', attachments: [],
  in_reply_to: null, references: [], reply_to_id: null, remind_days: null, calendar: null,
})

/** Splits a recipient line on commas outside quotes and angle brackets. */
export function recipients(line: string): string[] {
  const out: string[] = []
  let part = '', quoted = false, angle = false
  for (const c of line) {
    if (c === '"') quoted = !quoted
    else if (c === '<') angle = true
    else if (c === '>') angle = false
    if ((c === ',' || c === ';') && !quoted && !angle) {
      out.push(part)
      part = ''
    } else part += c
  }
  out.push(part)
  return out.map((p) => p.trim()).filter(Boolean)
}

export const address = (recipient: string) => (recipient.match(/<([^>]*)>/)?.[1] ?? recipient).trim().toLowerCase()

export const person = (name: string, addr: string) => (name ? `"${name.replace(/"/g, '')}" <${addr}>` : addr)

const prefixed = (prefix: 'Re' | 'Fwd', subject: string) =>
  new RegExp(`^${prefix === 'Fwd' ? '(fwd|fw)' : prefix}:`, 'i').test(subject) ? subject : `${prefix}: ${subject}`

export const escapeHtml = (s: string) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;')

const quote = (text: string) =>
  `<blockquote style="margin:0 0 0 4px;padding-left:12px;border-left:2px solid #ccc">${escapeHtml(text.trim()).replace(/\n/g, '<br>')}</blockquote>`

/** A reply or forward of `head`, ready for the composer. `html` holds the quoted part. */
export function answer(kind: 'reply' | 'all' | 'forward', head: Head, body: Body, account: Account, date: string): Draft {
  const draft = emptyDraft(account.id)
  const mine = account.email.toLowerCase()
  const from = person(head.from_name, head.from_addr)
  if (kind === 'forward') {
    draft.subject = prefixed('Fwd', head.subject)
    const header = `---------- Forwarded message ----------\nFrom: ${from}\nDate: ${date}\nSubject: ${head.subject}\nTo: ${head.recipients}\n\n`
    draft.html = quote(header + body.text)
    return draft
  }
  // Replying to a message of one's own goes to the people it was sent to.
  const own = head.from_addr.toLowerCase() === mine
  const sender = own ? recipients(head.recipients) : recipients(body.reply_to || from)
  draft.to = sender.join(', ')
  if (kind === 'all') {
    const seen = new Set([mine, ...sender.map(address)])
    const others = [...(own ? [] : recipients(head.recipients)), ...recipients(head.cc)].filter((r) => {
      const a = address(r)
      return a.includes('@') && !seen.has(a) && !!seen.add(a)
    })
    draft.cc = others.join(', ')
  }
  draft.subject = prefixed('Re', head.subject)
  draft.in_reply_to = head.message_id || null
  draft.references = head.message_id ? [...body.references.filter((r) => r !== head.message_id), head.message_id] : body.references
  draft.reply_to_id = head.id
  draft.html = `<p>On ${escapeHtml(date)}, ${escapeHtml(from)} wrote:</p>${quote(body.text)}`
  return draft
}

/** `mailto:a@b.c?subject=…&body=…` */
export function fromMailto(link: string, account_id: number): Draft {
  const draft = emptyDraft(account_id)
  const [to, query = ''] = link.replace(/^mailto:/i, '').split('?', 2)
  const decode = (s: string) => {
    try {
      return decodeURIComponent(s)
    } catch {
      return s
    }
  }
  draft.to = decode(to!)
  for (const pair of query.split('&')) {
    const [key = '', value = ''] = pair.split('=', 2)
    const k = key.toLowerCase()
    if (k === 'to') draft.to = [draft.to, decode(value)].filter(Boolean).join(', ')
    else if (k === 'cc' || k === 'bcc' || k === 'subject') draft[k] = decode(value).replace(/[\r\n]+/g, ' ')
    else if (k === 'body') draft.html = escapeHtml(decode(value)).replace(/\r?\n/g, '<br>')
  }
  return draft
}

const host = (url: string) => {
  try {
    return new URL(url).hostname.replace(/^www\./, '').toLowerCase()
  } catch {
    return ''
  }
}

/** The text of a link names one site and the link goes to another. */
export function misleading(text: string, href: string): boolean {
  const shown = text.trim().match(/^(?:https?:\/\/)?((?:[\p{L}\p{N}-]+\.)+\p{L}{2,})(?:[/?#:]\S*)?$/u)?.[1]
  if (!shown || !/^https?:/i.test(href)) return false
  const real = host(href)
  const named = host(`http://${shown}`)
  return !(real === named || real.endsWith(`.${named}`))
}

/** Sender checks the receiving server reported as failed. */
export const failedChecks = (auth: string) => [...auth.matchAll(/(spf|dkim|dmarc)=(fail|softfail|permerror)/g)].map((m) => m[1]!.toUpperCase())

/** What to say under a Gmail app password as it is typed: Google's are 16 letters, shown in fours. */
export function appPasswordNote(typed: string): { state: 'typing' | 'ok' | 'wrong'; text: string } | null {
  const value = typed.replace(/\s/g, '')
  if (!value) return null
  if (/^[a-z]{16}$/i.test(value)) return { state: 'ok', text: 'That looks like an app password' }
  if (/^[a-z]{1,15}$/i.test(value)) return { state: 'typing', text: `${value.length} of 16 letters` }
  return { state: 'wrong', text: 'An app password is exactly 16 letters. This looks like a different password.' }
}

/** A typed folder name as it will be listed: "Work/Clients" is a folder inside Work. */
export const folderLabel = (typed: string) => typed.split('/').map((part) => part.trim()).filter(Boolean).join(' / ')

export interface Filter {
  read: '' | 'unread' | 'read'
  starred: boolean
  attach: boolean
  importance: '' | 'important' | 'low'
  waiting: boolean
  kind: '' | 'people' | 'list'
  tag: string
  from: string
  subject: string
  /** Days. */
  newer: string
  older: string
  /** Megabytes. */
  larger: string
}
export const NO_FILTER: Filter = { read: '', starred: false, attach: false, importance: '', waiting: false, kind: '', tag: '', from: '', subject: '', newer: '', older: '', larger: '' }

export const PERIODS: Record<string, string> = { 1: '24 hours', 7: '7 days', 30: '30 days', 90: '3 months', 365: 'a year' }

/** Each filter that is on: the search words for it, which the database understands, and what a person calls it. */
function filterParts(f: Filter): { key: keyof Filter; query: string; label: string }[] {
  // Quotes hold a value together, so it can't have its own.
  const quoted = (v: string) => `"${v.replace(/"/g, '').trim()}"`
  const parts: [keyof Filter, string, string][] = [
    ['read', `is:${f.read}`, f.read === 'read' ? 'Read' : 'Unread'],
    ['importance', `is:${f.importance}`, f.importance === 'low' ? 'Can wait' : 'Important'],
    ['waiting', 'is:waiting', 'Needs my reply'],
    ['starred', 'is:starred', 'Starred'],
    ['attach', 'has:attachment', 'With attachments'],
    ['kind', `is:${f.kind}`, f.kind === 'list' ? 'Mailing lists' : 'From people'],
    ['tag', `tag:${quoted(f.tag)}`, `Tag: ${f.tag}`],
    ['from', `from:${quoted(f.from)}`, `From: ${f.from}`],
    ['subject', `subject:${quoted(f.subject)}`, `Subject: ${f.subject}`],
    ['newer', `newer:${f.newer}d`, `Last ${PERIODS[f.newer] ?? `${f.newer} days`}`],
    ['older', `older:${f.older}d`, `Older than ${PERIODS[f.older] ?? `${f.older} days`}`],
    ['larger', `larger:${f.larger}`, `Over ${f.larger} MB`],
  ]
  return parts.filter(([key]) => (typeof f[key] === 'string' ? (f[key] as string).trim() : f[key])).map(([key, query, label]) => ({ key, query, label }))
}
export const filterQuery = (f: Filter) => filterParts(f).map((p) => p.query).join(' ')
export const filterChips = (f: Filter) => filterParts(f).map(({ key, label }) => ({ key, label }))

export const GROUPS = {
  none: 'No groups', date: 'Date', month: 'Month', sender: 'Sender', company: 'Company', account: 'Account',
  importance: 'Importance', read: 'Unread first', kind: 'People and lists', tag: 'Tag',
} as const
export type Group = keyof typeof GROUPS

export const domainOf = (addr: string) => addr.slice(addr.lastIndexOf('@') + 1).toLowerCase()
export const LEVELS = ['Can wait', 'Normal', 'Important'] as const
const KINDS = { person: ['People', 0], automated: ['Automated', 1], list: ['Mailing lists', 2] } as const

export interface Place { now?: Date; accounts?: Map<number, string> }

/** The group a row is listed under: its heading, and where the group goes. */
export function groupOf(row: Row, group: Group, { now = new Date(), accounts }: Place = {}): { name: string; rank: number | string } {
  switch (group) {
    case 'sender':
      return { name: row.from_name || row.from_addr, rank: row.from_addr.toLowerCase() }
    case 'company':
      return { name: domainOf(row.from_addr) || 'No address', rank: domainOf(row.from_addr) }
    case 'tag':
      // A conversation with several tags is listed once, under the first.
      return row.tags[0] ? { name: row.tags[0], rank: `0${row.tags[0].toLowerCase()}` } : { name: 'No tag', rank: '1' }
    case 'account':
      return { name: accounts?.get(row.account_id) ?? '', rank: row.account_id }
    case 'importance':
      return { name: LEVELS[row.level] ?? LEVELS[1], rank: 2 - row.level }
    case 'read':
      return row.unread ? { name: 'Unread', rank: 0 } : { name: 'Read', rank: 1 }
    case 'kind':
      return { name: KINDS[row.kind][0], rank: KINDS[row.kind][1] }
    case 'month': {
      const d = new Date(row.date * 1000)
      return { name: d.toLocaleDateString(undefined, { month: 'long', year: 'numeric' }), rank: -(d.getFullYear() * 12 + d.getMonth()) }
    }
  }
  if (row.nudge) return { name: 'No reply yet', rank: 0 }
  const day = (back: number) => new Date(now.getFullYear(), now.getMonth(), now.getDate() - back).getTime() / 1000
  const found = ([['Today', 0], ['Yesterday', 1], ['Last 7 days', 7], ['Last 30 days', 30]] as const).findIndex(([, back]) => row.date >= day(back))
  const at = found < 0 ? 4 : found
  return { name: ['Today', 'Yesterday', 'Last 7 days', 'Last 30 days', 'Older'][at], rank: at + 1 }
}

/** Puts each group's rows together, so moving through the list follows what is on screen. */
export function arrange(rows: Row[], group: Group, place: Place = {}): Row[] {
  if (group === 'none') return rows
  const ranks = rows.map((r) => groupOf(r, group, place).rank)
  // Senders and companies keep the order of their newest message.
  const newest = group === 'sender' || group === 'company'
  const first = new Map<number | string, number>()
  ranks.forEach((rank, i) => first.has(rank) || first.set(rank, i))
  const key = (i: number) => (newest ? first.get(ranks[i])! : ranks[i])
  return rows.map((_, i) => i).sort((a, b) => (key(a) < key(b) ? -1 : key(a) > key(b) ? 1 : a - b)).map((i) => rows[i])
}

/** A list the person saved: where to look, what to show and how. */
export interface View {
  id: string
  name: string
  /** `inbox`, `all`, `folder:7` and so on. */
  view: string
  account: number | null
  query: string
  filter: Filter
  group: Group
  /** Opened when the app starts. */
  start: boolean
}
export type Look = Pick<View, 'view' | 'account' | 'query' | 'filter' | 'group'>

/** Saved views as they are now, whatever version wrote them. */
export const readViews = (saved: unknown[] = []): View[] =>
  (saved as Partial<View>[])
    .filter((v) => v && typeof v.id === 'string' && typeof v.name === 'string')
    .map((v) => ({
      id: v.id!, name: v.name!, view: v.view ?? 'inbox', account: v.account ?? null, query: v.query ?? '',
      filter: { ...NO_FILTER, ...v.filter }, group: v.group && v.group in GROUPS ? v.group : 'none', start: !!v.start,
    }))

/** The same list written the way views are saved: a tag or "unread" is a filter, not a place. */
export function lookOf({ view, account, query, filter, group }: Look): Look {
  const look = { view, account, query: query.trim(), filter, group }
  if (view === 'unread') return { ...look, view: 'inbox', filter: { ...filter, read: 'unread' } }
  if (view.startsWith('tag:')) return { ...look, view: 'all', filter: { ...filter, tag: view.slice(4) } }
  return look
}
export const sameLook = (a: Look, b: Look) =>
  a.view === b.view && a.account === b.account && a.query === b.query && a.group === b.group && filterQuery(a.filter) === filterQuery(b.filter)

const PROVIDERS: Record<string, string> = {
  google: 'Gmail', outlook: 'Outlook', microsoft365: 'Microsoft 365', icloud: 'iCloud', yahoo: 'Yahoo', aol: 'AOL', fastmail: 'Fastmail', zoho: 'Zoho', gmx: 'GMX', proton: 'Proton',
}
/** What to call an account: its provider, or its address when that isn't telling. */
export const accountLabel = (a: Account, all: Account[]) =>
  PROVIDERS[a.provider] && all.filter((b) => b.provider === a.provider).length === 1 ? PROVIDERS[a.provider]! : a.email

/** Gives each new account a view of its inbox, once. `null` when there is nothing to add. */
export function starterViews(accounts: Account[], views: View[], seeded: number[]): { views: View[]; seeded: number[] } | null {
  const fresh = accounts.filter((a) => !seeded.includes(a.id))
  if (!fresh.length) return null
  const added = fresh.map((a): View => {
    const label = accountLabel(a, accounts)
    return { id: crypto.randomUUID(), name: views.some((v) => v.name === label) ? a.email : label, view: 'inbox', account: a.id, query: '', filter: NO_FILTER, group: 'none', start: false }
  })
  return { views: [...views, ...added], seeded: [...seeded, ...fresh.map((a) => a.id)] }
}

/** Views after a tag got another name, or was deleted (`null`). */
export const viewsFollowTag = (views: View[], old: string, name: string | null) => views.map((v) => (v.filter.tag === old ? { ...v, filter: { ...v.filter, tag: name ?? '' } } : v))
/** Views after folders were deleted: they show the inbox instead. */
export const viewsFollowFolders = (views: View[], gone: number[]) => views.map((v) => (gone.some((id) => v.view === `folder:${id}`) ? { ...v, view: 'inbox' } : v))

/** Splits typed or pasted recipients into those that are finished and what is still being typed. */
export function splitRecipients(line: string): { done: string[]; typing: string } {
  const parts = recipients(line)
  const ended = /[,;\n]\s*$/.test(line) && !/"[^"]*$/.test(line.replace(/"[^"]*"/g, ''))
  return ended ? { done: parts, typing: '' } : { done: parts.slice(0, -1), typing: parts.at(-1) ?? '' }
}
export const validRecipient = (r: string) => /^[^\s@<>]+@[^\s@<>]+\.[^\s@<>]+$/.test(address(r))
