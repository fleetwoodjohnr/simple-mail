// The text rules of mail that the window decides itself.
import type { Account, Draft, Head, Body } from './ipc'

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
