import { useEffect, useRef, useState } from 'react'
import { Archive, Ban, CalendarDays, Clock, Download, FolderInput, Forward, Mail, Reply, ReplyAll, ShieldAlert, Star, Tag, Trash2 } from 'lucide-react'
import { api, errorMessage, type Head, type Message } from '../lib/ipc'
import { clock, fullDate, initials, size, when } from '../lib/format'
import { failedChecks, misleading } from '../lib/mail'
import { Btn, CtxContent, CtxMenu, CtxTrigger, IconBtn, Menu, MenuContent, MenuItem, MenuTrigger, Modal, cx } from '../ui'
import { act, attempt, composeLink, imageProxy, isDark, reply } from './actions'
import { handleKeydown } from './commands'
import { MoveItems, snoozes } from './MessageList'
import { TagChip, TagItems } from './Tags'
import { set, toast, useApp } from './store'

/**
 * The message itself, in a frame where nothing of its own can run. Its links are opened from outside.
 * "allow-scripts" is there only because WebKit otherwise drops the clicks our listeners wait for;
 * scripts are removed by the sanitizer and forbidden by the frame's content policy
 * (script-src 'none'), which e2e/smoke.py checks by trying.
 */
function Frame({ html, onLink, onHover }: { html: string; onLink: (href: string, text: string) => void; onHover: (href: string) => void }) {
  const ref = useRef<HTMLIFrameElement>(null)
  const [height, setHeight] = useState(80)
  const watcher = useRef<ResizeObserver | null>(null)
  useEffect(() => () => watcher.current?.disconnect(), [])

  const wire = () => {
    const doc = ref.current?.contentDocument
    if (!doc?.body) return
    const link = (target: EventTarget | null) => (target as Element | null)?.closest?.('a[href], area[href]') as HTMLAnchorElement | null
    const click = (e: MouseEvent) => {
      const a = link(e.target)
      if (!a) return
      e.preventDefault()
      onLink(a.getAttribute('href') ?? '', a.textContent ?? '')
    }
    doc.addEventListener('click', click)
    doc.addEventListener('auxclick', click)
    doc.addEventListener('mouseover', (e) => onHover(link(e.target)?.getAttribute('href') ?? ''))
    // Shortcuts keep working after a click into the message.
    doc.addEventListener('keydown', handleKeydown)
    const measure = () => setHeight(Math.ceil(doc.documentElement.getBoundingClientRect().height))
    watcher.current?.disconnect()
    watcher.current = new ResizeObserver(measure)
    watcher.current.observe(doc.documentElement)
    measure()
  }

  return <iframe ref={ref} title="Message" srcDoc={html} onLoad={wire} sandbox="allow-same-origin allow-scripts" className="w-full border-0" style={{ height }} />
}

function Invitation({ head, message }: { head: Head; message: Message }) {
  const calendars = useApp((s) => s.calendars)
  const writable = calendars.filter((c) => !c.readonly && (c.kind === 'local' || c.kind === 'dav'))
  const [calendar, setCalendar] = useState<number | null>(null)
  const [answered, setAnswered] = useState('')
  const event = message.event!
  const chosen = calendar ?? (writable.find((c) => c.account_id === head.account_id) ?? writable[0])?.id ?? null
  const respond = (status: 'ACCEPTED' | 'TENTATIVE' | 'DECLINED', word: string) =>
    void attempt(async () => {
      await api.respond(head.id, status, chosen)
      setAnswered(word)
    })
  return (
    <div className="mb-3 rounded-xl border border-border bg-panel-2 p-3">
      <div className="flex items-start gap-3">
        <CalendarDays className="mt-0.5 size-5 shrink-0 text-accent" />
        <div className="min-w-0 flex-1">
          <div className="font-semibold">{event.summary || 'Invitation'}</div>
          <div className="text-text-2">
            {event.all_day ? new Date(event.start * 1000).toLocaleDateString(undefined, { dateStyle: 'full', timeZone: 'UTC' }) : `${fullDate(event.start)} – ${clock(event.end)}`}
          </div>
          {event.location && <div className="text-text-2">{event.location}</div>}
          {event.organizer && <div className="text-[12px] text-text-3">Organised by {event.organizer}</div>}
        </div>
      </div>
      {event.cancelled ? (
        <p className="mt-2 text-danger">This event was cancelled.</p>
      ) : answered ? (
        <p className="mt-2 text-text-2">You answered: {answered}</p>
      ) : (
        <div className="mt-2 flex flex-wrap items-center gap-2">
          <Btn size="sm" variant="primary" onClick={() => respond('ACCEPTED', 'Accepted')}>Accept</Btn>
          <Btn size="sm" onClick={() => respond('TENTATIVE', 'Maybe')}>Maybe</Btn>
          <Btn size="sm" onClick={() => respond('DECLINED', 'Declined')}>Decline</Btn>
          {writable.length > 0 && (
            <label className="ml-auto flex items-center gap-1.5 text-[12px] text-text-2">
              Add to
              <select value={chosen ?? ''} onChange={(e) => setCalendar(Number(e.target.value))} className="h-7 rounded-md border border-border bg-panel px-1">
                {writable.map((c) => <option key={c.id} value={c.id}>{c.name}</option>)}
              </select>
            </label>
          )}
        </div>
      )}
    </div>
  )
}

function MessageCard({ head, initiallyOpen }: { head: Head; initiallyOpen: boolean }) {
  const [expanded, setExpanded] = useState(initiallyOpen)
  const [images, setImages] = useState(false)
  const [message, setMessage] = useState<Message | null>(null)
  const [problem, setProblem] = useState('')
  const [hover, setHover] = useState('')
  const [suspect, setSuspect] = useState<{ href: string; text: string } | null>(null)
  const theme = useApp((s) => s.theme)

  useEffect(() => {
    if (!expanded) return
    let current = true
    setProblem('')
    api.message(head.id, isDark(), images, imageProxy()).then(
      (m) => current && setMessage(m),
      (e) => current && setProblem(errorMessage(e))
    )
    return () => {
      current = false
    }
  }, [head.id, expanded, images, theme])

  const open = (href: string) => {
    if (/^mailto:/i.test(href)) composeLink(href)
    else void attempt(() => api.openUrl(href))
  }
  const link = (href: string, text: string) => (misleading(text, href) ? setSuspect({ href, text: text.trim() }) : open(href))
  const failed = failedChecks(head.auth)
  const name = head.from_name || head.from_addr
  const body = message?.body

  return (
    <article className="rounded-xl border border-border bg-panel">
      <header className="flex cursor-default items-center gap-3 px-4 py-3" onClick={() => setExpanded(!expanded)}>
        <span className="flex size-8 shrink-0 items-center justify-center rounded-full bg-accent-soft text-[12px] font-semibold text-accent-ink">{initials(name)}</span>
        <div className="min-w-0 flex-1 leading-snug">
          <div className="flex items-baseline gap-2">
            <span className="truncate font-semibold">{name}</span>
            {head.from_name && <span className="truncate text-[12px] text-text-3 select-text">{head.from_addr}</span>}
          </div>
          <div className="truncate text-[12px] text-text-3">{expanded ? `To ${head.recipients}${head.cc ? `, ${head.cc}` : ''}` : head.snippet}</div>
        </div>
        <span className="shrink-0 text-[11.5px] text-text-3" title={fullDate(head.date)}>{when(head.date)}</span>
        {expanded && (
          <span className="flex" onClick={(e) => e.stopPropagation()}>
            <IconBtn label="Reply" shortcut="r" size="sm" onClick={() => void reply('reply', head.id)}><Reply className="size-3.5" /></IconBtn>
            <IconBtn label="Reply to all" shortcut="a" size="sm" onClick={() => void reply('all', head.id)}><ReplyAll className="size-3.5" /></IconBtn>
            <IconBtn label="Forward" shortcut="f" size="sm" onClick={() => void reply('forward', head.id)}><Forward className="size-3.5" /></IconBtn>
          </span>
        )}
      </header>
      {expanded && (
        <div className="px-4 pb-4">
          {(failed.length > 0 || head.role === 'spam') && (
            <p role="alert" className="mb-3 flex items-start gap-2 rounded-lg bg-danger/10 p-2.5 text-danger">
              <ShieldAlert className="mt-0.5 size-4 shrink-0" />
              <span>{failed.length > 0 ? `This message failed the ${failed.join(', ')} sender check. It may not be from who it says.` : 'This message is in Spam. Be careful with its links and files.'}</span>
            </p>
          )}
          {head.unsubscribe && (
            <p className="mb-2 flex items-center gap-2 text-[12px] text-text-3">
              Mailing list
              <button
                className="font-medium text-accent-ink hover:underline"
                onClick={() =>
                  void attempt(async () => {
                    const left = await api.unsubscribe(head.id)
                    if (left?.startsWith('mailto:')) composeLink(left)
                    else toast(left ? 'Opened the unsubscribe page' : 'Unsubscribed')
                  })
                }
              >
                Unsubscribe
              </button>
            </p>
          )}
          {!!body?.blocked && (
            <p className="mb-3 flex flex-wrap items-center gap-2 rounded-lg border border-border bg-panel-2 px-3 py-1.5 text-[12px] text-text-2">
              <span className="flex-1">Remote pictures are hidden so the sender can't tell you opened this.</span>
              <Btn size="sm" variant="ghost" onClick={() => setImages(true)}>Show</Btn>
              <Btn size="sm" variant="ghost" onClick={() => void attempt(async () => (await api.trustSender(head.from_addr), setImages(true)))}>Always from this sender</Btn>
            </p>
          )}
          {message?.event && <Invitation head={head} message={message} />}
          {problem ? <p className="text-danger">{problem}</p> : body ? <Frame html={body.html} onLink={link} onHover={setHover} /> : <p className="text-text-3">Loading…</p>}
          {!!body?.attachments.length && (
            <ul className="mt-3 flex flex-wrap gap-2">
              {body.attachments.map((a) => (
                <li key={a.index}>
                  <button
                    onClick={() => void attempt(async () => toast(`Saved to ${await api.saveAttachment(head.id, a.index)}`))}
                    title={a.risky ? 'This kind of file can run a program. Only open it if you were expecting it.' : 'Save to Downloads'}
                    className={cx('flex items-center gap-2 rounded-lg border px-3 py-1.5 hover:bg-hover', a.risky ? 'border-danger text-danger' : 'border-border')}
                  >
                    {a.risky ? <ShieldAlert className="size-4" /> : <Download className="size-4 text-text-3" />}
                    <span className="max-w-60 truncate">{a.name}</span>
                    <span className="text-[11.5px] text-text-3">{size(a.size)}</span>
                  </button>
                </li>
              ))}
            </ul>
          )}
          {hover && <p className="pointer-events-none fixed bottom-2 right-2 z-50 max-w-[50vw] truncate rounded-md border border-border bg-elev px-2 py-1 text-[11.5px] text-text-2 shadow">{hover}</p>}
        </div>
      )}
      <Modal
        open={!!suspect}
        onOpenChange={() => setSuspect(null)}
        title="This link goes somewhere else"
        description="The text of the link names one site, but it opens another. This is a common way to steal passwords."
        footer={
          <>
            <Btn onClick={() => setSuspect(null)} variant="primary">Don't open</Btn>
            <Btn onClick={() => (open(suspect!.href), setSuspect(null))}>Open anyway</Btn>
          </>
        }
      >
        <dl className="space-y-2 break-all select-text">
          <div><dt className="text-[12px] text-text-3">The text says</dt><dd>{suspect?.text}</dd></div>
          <div><dt className="text-[12px] text-text-3">It really opens</dt><dd className="font-semibold">{suspect?.href}</dd></div>
        </dl>
      </Modal>
    </article>
  )
}

export function Reader() {
  const thread = useApp((s) => s.thread)
  const open = useApp((s) => s.open)
  const view = useApp((s) => s.view)
  const selected = useApp((s) => s.selected)
  const flagged = useApp((s) => s.rows.find((r) => r.id === s.open)?.flagged ?? s.thread.some((h) => h.flagged))
  const last = thread[thread.length - 1]
  if (open === null || !last)
    return (
      <section aria-label="Reader" className="flex flex-1 flex-col items-center justify-center gap-3 bg-workspace text-text-3">
        <Mail className="size-10 opacity-40" />
        <p>{selected.length > 1 ? `${selected.length} conversations selected` : 'Select a conversation to read it'}</p>
      </section>
    )
  const ids = () => [open]
  const tags = [...new Set(thread.flatMap((h) => h.tags))].sort()
  const bin = view === 'trash' || view === 'spam'
  return (
    <section aria-label="Reader" className="flex min-w-0 flex-1 flex-col bg-workspace">
      <div className="flex shrink-0 items-center gap-1 border-b border-border bg-panel px-3 py-1.5">
        <IconBtn label="Archive" shortcut="e" onClick={() => void act({ kind: 'archive' }, ids())}><Archive className="size-4" /></IconBtn>
        <IconBtn label={bin ? 'Delete for good' : 'Move to Trash'} shortcut="Delete" onClick={() => void act({ kind: bin ? 'delete' : 'trash' }, ids())}><Trash2 className="size-4" /></IconBtn>
        <IconBtn label={view === 'spam' ? 'Not spam' : 'Mark as spam'} onClick={() => void act({ kind: view === 'spam' ? 'inbox' : 'spam' }, ids())}><Ban className="size-4" /></IconBtn>
        <IconBtn label="Mark as unread" shortcut="u" onClick={() => (void act({ kind: 'read', on: false }, ids()), set({ open: null, thread: [] }))}><Mail className="size-4" /></IconBtn>
        <Menu>
          <MenuTrigger asChild><IconBtn label="Snooze"><Clock className="size-4" /></IconBtn></MenuTrigger>
          <MenuContent>
            {snoozes().map((s) => (
              <MenuItem key={s.label} onSelect={() => void act({ kind: 'snooze', until: s.until }, ids())}>{s.label}</MenuItem>
            ))}
          </MenuContent>
        </Menu>
        <CtxMenu>
          <CtxTrigger asChild>
            <IconBtn label="Move to a folder" onClick={(e) => e.currentTarget.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, clientX: e.clientX, clientY: e.clientY }))}>
              <FolderInput className="size-4" />
            </IconBtn>
          </CtxTrigger>
          <CtxContent><MoveItems ids={ids} kind="move" /></CtxContent>
        </CtxMenu>
        <Menu>
          <MenuTrigger asChild><IconBtn label="Tag"><Tag className="size-4" /></IconBtn></MenuTrigger>
          <MenuContent>
            <TagItems ids={ids} has={(t) => tags.includes(t)} Item={MenuItem} />
          </MenuContent>
        </Menu>
        <IconBtn label={flagged ? 'Remove star' : 'Star'} shortcut="s" onClick={() => void act({ kind: 'star', on: !flagged }, ids())}>
          <Star className={cx('size-4', flagged && 'fill-warn text-warn')} />
        </IconBtn>
      </div>
      <div className="min-h-0 flex-1 space-y-3 overflow-y-auto p-4">
        <h1 className="px-1 text-[18px] font-semibold tracking-[-0.01em] select-text">{last.subject || '(no subject)'}</h1>
        {tags.length > 0 && (
          <div className="flex flex-wrap gap-1.5 px-1">
            {tags.map((t) => <TagChip key={t} name={t} onRemove={() => void act({ kind: 'untag', tag: t }, ids())} />)}
          </div>
        )}
        {thread.map((head, i) => (
          <MessageCard key={head.id} head={head} initiallyOpen={i === thread.length - 1 || head.unread} />
        ))}
        <div className="flex gap-2 px-1 pb-6">
          <Btn onClick={() => void reply('reply')}><Reply className="size-4" /> Reply</Btn>
          {(last.cc || last.recipients.includes(',')) && <Btn onClick={() => void reply('all')}><ReplyAll className="size-4" /> Reply all</Btn>}
          <Btn onClick={() => void reply('forward')}><Forward className="size-4" /> Forward</Btn>
        </div>
      </div>
    </section>
  )
}
