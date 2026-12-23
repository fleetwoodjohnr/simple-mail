import { useEffect, useRef, useState } from 'react'
import { Bold, ChevronDown, Italic, Link, List, ListOrdered, Paperclip, Send, Trash2, Underline, X } from 'lucide-react'
import { api, errorMessage, type Attach, type Draft } from '../lib/ipc'
import { size } from '../lib/format'
import { escapeHtml, recipients } from '../lib/mail'
import { Btn, IconBtn, Menu, MenuContent, MenuItem, MenuLabel, MenuSep, MenuTrigger, cx, inputCls } from '../ui'
import { attempt, compose, morning, nextMonday } from './actions'
import { get, set, toast, useApp } from './store'

const LIMIT = 25_000_000

function Recipients({ label, value, onChange, autoFocus, children }: { label: string; value: string; onChange: (v: string) => void; autoFocus?: boolean; children?: React.ReactNode }) {
  const [found, setFound] = useState<[string, string][]>([])
  const [at, setAt] = useState(0)
  const typed = value.split(/[,;]/).pop()!.trim()
  const choose = ([addr, name]: [string, string]) => {
    const before = recipients(value).slice(0, typed ? -1 : undefined)
    onChange([...before, name && name !== addr ? `"${name.replace(/"/g, '')}" <${addr}>` : addr, ''].join(', '))
    setFound([])
  }
  return (
    <div className="relative flex items-center gap-2 border-b border-border px-4">
      <span className="w-12 shrink-0 text-text-3">{label}</span>
      <input
        autoFocus={autoFocus}
        aria-label={label}
        value={value}
        spellCheck={false}
        onChange={(e) => {
          onChange(e.target.value)
          const last = e.target.value.split(/[,;]/).pop()!.trim()
          setAt(0)
          if (!last) return setFound([])
          void api.contacts(last).then((c) => setFound(c.slice(0, 6)))
        }}
        onBlur={() => setTimeout(() => setFound([]), 150)}
        onKeyDown={(e) => {
          if (!found.length) return
          if (e.key === 'ArrowDown') (e.preventDefault(), setAt((at + 1) % found.length))
          else if (e.key === 'ArrowUp') (e.preventDefault(), setAt((at + found.length - 1) % found.length))
          else if (e.key === 'Enter' || e.key === 'Tab') (e.preventDefault(), choose(found[at]!))
          else if (e.key === 'Escape') (e.stopPropagation(), setFound([]))
        }}
        className="h-9 min-w-0 flex-1 bg-transparent outline-none"
      />
      {children}
      {found.length > 0 && (
        <ul role="listbox" className="absolute left-16 top-full z-10 min-w-64 rounded-xl border border-border bg-elev p-1 shadow-[var(--shadow-pop)]">
          {found.map((c, i) => (
            <li key={c[0]} role="option" aria-selected={i === at}>
              <button className={cx('flex w-full gap-2 rounded-lg px-2.5 py-1.5 text-left', i === at && 'bg-hover')} onMouseDown={(e) => (e.preventDefault(), choose(c))}>
                <span className="truncate">{c[1] || c[0]}</span>
                {c[1] && <span className="truncate text-text-3">{c[0]}</span>}
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  )
}

const read = (file: File) =>
  new Promise<Attach>((done, fail) => {
    const reader = new FileReader()
    reader.onload = () => done({ name: file.name, mime: file.type || 'application/octet-stream', data: String(reader.result).split(',')[1] ?? '' })
    reader.onerror = () => fail(new Error(`Couldn't read ${file.name}`))
    reader.readAsDataURL(file)
  })

const bytes = (a: Attach) => Math.floor((a.data.length * 3) / 4)

/** What a new message starts with: room to write, the signature, then whatever is quoted. */
function starting(draft: Draft): string {
  if (draft.id !== null) return draft.html
  const signature = get().accounts.find((a) => a.id === draft.account_id)?.signature ?? ''
  const signed = signature ? `<br><br><div>-- <br>${escapeHtml(signature).replace(/\n/g, '<br>')}</div>` : ''
  return `${draft.in_reply_to || !draft.html ? '<div><br></div>' : ''}${signed}${draft.html ? `<br>${draft.html}` : ''}`
}

export function Composer({ initial }: { initial: Draft }) {
  const accounts = useApp((s) => s.accounts)
  const templates = useApp((s) => s.settings?.templates ?? [])
  const [draft, setDraft] = useState(initial)
  const [copies, setCopies] = useState(!!(initial.cc || initial.bcc))
  const [at, setAt] = useState('')
  const [problem, setProblem] = useState('')
  const editor = useRef<HTMLDivElement>(null)
  const id = useRef(initial.id)
  const timer = useRef(0)
  const closed = useRef(false)
  const changed = useRef(false)
  const latest = useRef(draft)
  latest.current = draft

  useEffect(() => {
    editor.current!.innerHTML = starting(initial)
    if (initial.to) {
      editor.current!.focus()
      // Writing starts at the top, above the signature and the quote.
      window.getSelection()!.collapse(editor.current!.firstChild ?? editor.current, 0)
    }
    return () => window.clearTimeout(timer.current)
  }, [])

  const current = (): Draft => ({ ...latest.current, id: id.current, html: editor.current!.innerHTML, text: editor.current!.innerText })

  // Saved as you type; one save at a time so a new draft gets one id.
  const saving = useRef<Promise<unknown>>(Promise.resolve())
  const save = () =>
    (saving.current = saving.current.then(async () => {
      if (closed.current || !changed.current) return
      const saved = await attempt(() => api.saveDraft(current()))
      if (saved !== undefined) id.current = saved
    }))
  const touch = () => {
    changed.current = true
    window.clearTimeout(timer.current)
    timer.current = window.setTimeout(save, 1200)
  }
  const update = (part: Partial<Draft>) => {
    setDraft((d) => ({ ...d, ...part }))
    touch()
  }

  const close = () => {
    window.clearTimeout(timer.current)
    void save().then(() => {
      closed.current = true
    })
    set({ composing: null })
  }

  const discard = async () => {
    window.clearTimeout(timer.current)
    closed.current = true
    await saving.current
    if (id.current !== null) await attempt(() => api.deleteDraft(id.current!))
    set({ composing: null })
  }

  const send = async (when: number | null) => {
    setProblem('')
    window.clearTimeout(timer.current)
    await saving.current
    closed.current = true
    try {
      const queued = await api.send(current(), when)
      set({ composing: null })
      const seconds = get().settings?.undo_send_seconds ?? 10
      const takeBack = () => void attempt(async () => compose(await api.unsend(queued)))
      if (when) toast('Scheduled', { label: 'Undo', run: takeBack })
      else toast(seconds ? 'Sending…' : 'Sent', seconds ? { label: 'Undo', run: takeBack } : undefined, seconds || 4)
    } catch (e) {
      closed.current = false
      setProblem(errorMessage(e))
    }
  }

  const attach = async (files: FileList | null) => {
    if (!files?.length) return
    await attempt(async () => {
      const total = [...files].reduce((n, f) => n + f.size, latest.current.attachments.reduce((n, a) => n + bytes(a), 0))
      if (total > LIMIT) throw new Error('Attachments over 25 MB are refused by most mail servers. Share a link instead.')
      const added = await Promise.all([...files].map(read))
      update({ attachments: [...latest.current.attachments, ...added] })
    })
  }

  const format = (command: string, value?: string) => {
    editor.current!.focus()
    document.execCommand(command, false, value)
    touch()
  }
  const [link, setLink] = useState<string | null>(null)
  const range = useRef<Range | null>(null)
  const addLink = () => {
    const url = link!.trim()
    setLink(null)
    const selection = window.getSelection()!
    if (range.current) (selection.removeAllRanges(), selection.addRange(range.current))
    if (url) format('createLink', /^[a-z]+:/i.test(url) ? url : `https://${url}`)
  }

  const account = accounts.find((a) => a.id === draft.account_id)

  return (
    <div
      role="dialog"
      aria-label="New message"
      onKeyDown={(e) => {
        if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) (e.preventDefault(), void send(null))
        if (e.key === 'Escape') close()
      }}
      onDragOver={(e) => e.dataTransfer.types.includes('Files') && e.preventDefault()}
      onDrop={(e) => {
        if (!e.dataTransfer.files.length) return
        e.preventDefault()
        void attach(e.dataTransfer.files)
      }}
      className="pop-in fixed bottom-4 right-4 z-[70] flex h-[min(640px,calc(100vh-72px))] w-[min(640px,calc(100vw-32px))] flex-col overflow-hidden rounded-2xl border border-border bg-elev shadow-[var(--shadow-pop)]"
    >
      <header className="flex items-center gap-2 border-b border-border bg-panel-2 py-1.5 pl-4 pr-2">
        <span className="flex-1 truncate font-semibold">{draft.subject || 'New message'}</span>
        <IconBtn label="Save and close" tip={false} onClick={close}><X className="size-4" /></IconBtn>
      </header>
      {accounts.length > 1 && (
        <div className="flex items-center gap-2 border-b border-border px-4">
          <span className="w-12 shrink-0 text-text-3">From</span>
          <span className="size-2 rounded-full" style={{ background: account?.color }} />
          <select aria-label="From" value={draft.account_id} onChange={(e) => update({ account_id: Number(e.target.value) })} className="h-9 flex-1 bg-transparent outline-none">
            {accounts.map((a) => <option key={a.id} value={a.id} className="bg-elev">{a.name ? `${a.name} <${a.email}>` : a.email}</option>)}
          </select>
        </div>
      )}
      <Recipients label="To" value={draft.to} onChange={(to) => update({ to })} autoFocus={!initial.to}>
        {!copies && <button className="text-[12px] text-text-3 hover:text-text" onClick={() => setCopies(true)}>Cc Bcc</button>}
      </Recipients>
      {copies && (
        <>
          <Recipients label="Cc" value={draft.cc} onChange={(cc) => update({ cc })} />
          <Recipients label="Bcc" value={draft.bcc} onChange={(bcc) => update({ bcc })} />
        </>
      )}
      <input aria-label="Subject" placeholder="Subject" value={draft.subject} onChange={(e) => update({ subject: e.target.value })} className="h-9 shrink-0 border-b border-border bg-transparent px-4 font-medium outline-none" />
      <div
        ref={editor}
        role="textbox"
        aria-multiline
        aria-label="Message"
        contentEditable
        suppressContentEditableWarning
        onInput={touch}
        onPaste={(e) => {
          // Pasted pages can carry trackers and styles; only their words are taken.
          if (e.clipboardData.files.length) return (e.preventDefault(), void attach(e.clipboardData.files))
          e.preventDefault()
          document.execCommand('insertText', false, e.clipboardData.getData('text/plain'))
        }}
        onDrop={(e) => !e.dataTransfer.files.length && e.preventDefault()}
        className="min-h-0 flex-1 overflow-y-auto px-4 py-3 text-[14px] leading-relaxed outline-none select-text [&_a]:text-accent-ink [&_a]:underline [&_blockquote]:text-text-2 [&_ol]:list-decimal [&_ol]:pl-6 [&_ul]:list-disc [&_ul]:pl-6"
      />
      {draft.attachments.length > 0 && (
        <ul className="flex max-h-24 flex-wrap gap-2 overflow-y-auto border-t border-border px-4 py-2">
          {draft.attachments.map((a, i) => (
            <li key={`${a.name}${i}`} className="flex items-center gap-1.5 rounded-lg border border-border py-0.5 pl-2.5 pr-1 text-[12px]">
              <span className="max-w-52 truncate">{a.name}</span>
              <span className="text-text-3">{size(bytes(a))}</span>
              <IconBtn label={`Remove ${a.name}`} tip={false} size="sm" onClick={() => update({ attachments: draft.attachments.filter((_, j) => j !== i) })}><X className="size-3" /></IconBtn>
            </li>
          ))}
        </ul>
      )}
      {link !== null && (
        <form className="flex gap-2 border-t border-border px-4 py-2" onSubmit={(e) => (e.preventDefault(), addLink())}>
          <input autoFocus aria-label="Web address" placeholder="Web address for the selected text" value={link} onChange={(e) => setLink(e.target.value)} className={inputCls} />
          <Btn type="submit" variant="primary">Add link</Btn>
        </form>
      )}
      {problem && <p role="alert" className="px-4 py-1.5 text-danger">{problem}</p>}
      <footer className="flex items-center gap-1 border-t border-border bg-panel-2 px-3 py-2">
        <Btn variant="primary" className="rounded-r-none" onClick={() => void send(null)}><Send className="size-3.5" /> Send</Btn>
        <Menu>
          <MenuTrigger asChild><Btn variant="primary" aria-label="Send later" className="-ml-1 rounded-l-none px-1.5"><ChevronDown className="size-4" /></Btn></MenuTrigger>
          <MenuContent>
            <MenuLabel>Send later</MenuLabel>
            <MenuItem onSelect={() => void send(morning(1))}>Tomorrow morning</MenuItem>
            <MenuItem onSelect={() => void send(nextMonday())}>Monday morning</MenuItem>
            <MenuItem onSelect={() => setAt(at || new Date(Date.now() + 3_600_000 - new Date().getTimezoneOffset() * 60_000).toISOString().slice(0, 16))}>Pick a time…</MenuItem>
            <MenuSep />
            <MenuLabel>Remind me if no reply</MenuLabel>
            {([[null, 'Off'], [1, 'After 1 day'], [3, 'After 3 days'], [7, 'After a week']] as const).map(([days, label]) => (
              <MenuItem key={label} onSelect={() => update({ remind_days: days })}>{draft.remind_days === days ? `✓ ${label}` : label}</MenuItem>
            ))}
          </MenuContent>
        </Menu>
        {at && (
          <form className="flex items-center gap-1" onSubmit={(e) => (e.preventDefault(), void send(Math.floor(new Date(at).getTime() / 1000)))}>
            <input type="datetime-local" aria-label="Send at" value={at} onChange={(e) => setAt(e.target.value)} className={cx(inputCls, 'w-48')} />
            <Btn type="submit">Schedule</Btn>
            <IconBtn label="Don't schedule" tip={false} onClick={() => setAt('')}><X className="size-3.5" /></IconBtn>
          </form>
        )}
        {!at && (
          <div className="ml-2 flex gap-0.5" onMouseDown={(e) => e.preventDefault()}>
            <IconBtn label="Bold" shortcut="Mod-b" onClick={() => format('bold')}><Bold className="size-4" /></IconBtn>
            <IconBtn label="Italic" shortcut="Mod-i" onClick={() => format('italic')}><Italic className="size-4" /></IconBtn>
            <IconBtn label="Underline" shortcut="Mod-u" onClick={() => format('underline')}><Underline className="size-4" /></IconBtn>
            <IconBtn label="Bulleted list" onClick={() => format('insertUnorderedList')}><List className="size-4" /></IconBtn>
            <IconBtn label="Numbered list" onClick={() => format('insertOrderedList')}><ListOrdered className="size-4" /></IconBtn>
            <IconBtn
              label="Link"
              onClick={() => {
                const selection = window.getSelection()
                range.current = selection?.rangeCount ? selection.getRangeAt(0).cloneRange() : null
                setLink('')
              }}
            >
              <Link className="size-4" />
            </IconBtn>
          </div>
        )}
        <div className="flex-1" />
        {draft.remind_days && <span className="text-[11.5px] text-text-3">Reminder in {draft.remind_days} d</span>}
        {templates.length > 0 && (
          <Menu>
            <MenuTrigger asChild><Btn variant="ghost" size="sm">Templates</Btn></MenuTrigger>
            <MenuContent>
              {templates.map((t) => (
                <MenuItem key={t.name} onSelect={() => format('insertText', t.body)}>{t.name}</MenuItem>
              ))}
            </MenuContent>
          </Menu>
        )}
        <label className="inline-flex size-7 cursor-default items-center justify-center rounded-md text-text-2 hover:bg-hover" title="Attach files">
          <Paperclip className="size-4" />
          <input type="file" multiple aria-label="Attach files" className="sr-only" onChange={(e) => void attach(e.target.files).then(() => (e.target.value = ''))} />
        </label>
        <IconBtn label="Discard" onClick={() => void discard()}><Trash2 className="size-4" /></IconBtn>
      </footer>
    </div>
  )
}
