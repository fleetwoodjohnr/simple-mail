import { useEffect, useRef, useState } from 'react'
import { Bold, ChevronDown, FileText, Italic, Link, List, ListOrdered, Maximize2, Minimize2, Minus, Paperclip, Send, Trash2, Underline, X } from 'lucide-react'
import { api, errorMessage, type Attach, type Draft } from '../lib/ipc'
import { size } from '../lib/format'
import { escapeHtml } from '../lib/mail'
import { Btn, IconBtn, Menu, MenuContent, MenuItem, MenuLabel, MenuSep, MenuTrigger, Select, cx, inputCls } from '../ui'
import { Recipients } from './Recipients'
import { attempt, compose, morning, nextMonday } from './actions'
import { get, set, toast, useApp } from './store'

const LIMIT = 25_000_000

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
  const [saved, setSaved] = useState(initial.id !== null)
  const [dropping, setDropping] = useState(false)
  const size_ = useApp((s) => s.composer)
  const editor = useRef<HTMLDivElement>(null)
  const id = useRef(initial.id)
  const timer = useRef(0)
  const closed = useRef(false)
  const changed = useRef(false)
  const edits = useRef(0)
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
      const at = edits.current
      const saved = await attempt(() => api.saveDraft(current()))
      if (saved === undefined) return
      id.current = saved
      if (at === edits.current) setSaved(true)
    }))
  const touch = () => {
    changed.current = true
    edits.current++
    setSaved(false)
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

  const minimized = size_ === 'minimized'
  const expanded = size_ === 'expanded'

  return (
    <>
      {expanded && <div aria-hidden className="fade-in fixed inset-0 z-[69] bg-[#17212f]/30 dark:bg-black/55" onClick={() => set({ composer: 'docked' })} />}
      <div
        role="dialog"
        aria-label="New message"
        onKeyDown={(e) => {
          if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) (e.preventDefault(), void send(null))
          if (e.key === 'Escape') close()
        }}
        onDragOver={(e) => e.dataTransfer.types.includes('Files') && (e.preventDefault(), setDropping(true))}
        onDragLeave={(e) => !e.currentTarget.contains(e.relatedTarget as Node | null) && setDropping(false)}
        onDrop={(e) => {
          setDropping(false)
          if (!e.dataTransfer.files.length) return
          e.preventDefault()
          void attach(e.dataTransfer.files)
        }}
        className={cx(
          'pop-in fixed z-[70] flex flex-col overflow-hidden rounded-[18px] bg-elev shadow-[var(--shadow-pop)]',
          minimized && 'bottom-4 right-4 w-[320px]',
          expanded && 'inset-0 m-auto h-[min(860px,calc(100vh-64px))] w-[min(960px,calc(100vw-64px))]',
          size_ === 'docked' && 'bottom-4 right-4 h-[min(680px,calc(100vh-76px))] w-[min(620px,calc(100vw-32px))]'
        )}
      >
        <header className={cx('flex shrink-0 items-center gap-0.5 py-2 pl-5 pr-2.5', minimized && 'cursor-pointer')} onClick={() => minimized && set({ composer: 'docked' })}>
          <span className="min-w-0 flex-1 truncate text-[14px] font-semibold">{(minimized && draft.subject) || (initial.in_reply_to ? 'Reply' : 'New message')}</span>
          <span role="status" className="mr-2 text-[12px] text-text-3">{saved ? 'Saved in Drafts' : ''}</span>
          <span className="flex" onClick={(e) => e.stopPropagation()}>
            <IconBtn label={minimized ? 'Restore' : 'Minimise message'} tip={false} onClick={() => set({ composer: minimized ? 'docked' : 'minimized' })}>{minimized ? <Maximize2 className="size-3.5" /> : <Minus className="size-4" />}</IconBtn>
            {!minimized && <IconBtn label={expanded ? 'Dock' : 'Expand'} tip={false} onClick={() => set({ composer: expanded ? 'docked' : 'expanded' })}>{expanded ? <Minimize2 className="size-3.5" /> : <Maximize2 className="size-3.5" />}</IconBtn>}
            <IconBtn label="Save and close" tip={false} onClick={close}><X className="size-4" /></IconBtn>
          </span>
        </header>
        {/* Shrunk, not removed or hidden: the text lives in the page, and hidden text loses its lines when saved. */}
        <div inert={minimized} className={cx('relative flex min-h-0 flex-col overflow-hidden', minimized ? 'h-0' : 'flex-1')}>
          {accounts.length > 1 && (
            <div className="flex items-center gap-3 border-b border-border px-5 py-1">
              <span className="w-10 shrink-0 text-text-3">From</span>
              <span className="size-2 shrink-0 rounded-full" style={{ background: account?.color }} />
              <Select aria-label="From" value={draft.account_id} onChange={(e) => update({ account_id: Number(e.target.value) })} className="!border-transparent !bg-transparent !pl-0">
                {accounts.map((a) => <option key={a.id} value={a.id}>{a.name ? `${a.name} <${a.email}>` : a.email}</option>)}
              </Select>
            </div>
          )}
          <Recipients label="To" value={initial.to} onChange={(to) => update({ to })} autoFocus={!initial.to}>
            {!copies && <button type="button" className="h-7 shrink-0 rounded-md px-1.5 text-[12px] font-medium text-text-3 hover:bg-hover hover:text-text" onClick={() => setCopies(true)}>Cc Bcc</button>}
          </Recipients>
          {copies && (
            <>
              <Recipients label="Cc" value={initial.cc} onChange={(cc) => update({ cc })} />
              <Recipients label="Bcc" value={initial.bcc} onChange={(bcc) => update({ bcc })} />
            </>
          )}
          <input aria-label="Subject" placeholder="Subject" value={draft.subject} onChange={(e) => update({ subject: e.target.value })} className="h-[52px] shrink-0 bg-transparent px-5 pt-1 text-[18px] font-semibold tracking-[-0.015em] !outline-none placeholder:font-medium placeholder:text-text-3" />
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
            className="min-h-0 flex-1 overflow-y-auto px-5 py-2 text-[14.5px] leading-[1.65] !outline-none select-text [&_a]:text-accent-ink [&_a]:underline [&_blockquote]:text-text-2 [&_ol]:list-decimal [&_ol]:pl-6 [&_ul]:list-disc [&_ul]:pl-6"
          />
          {draft.attachments.length > 0 && (
            <ul aria-label="Attachments" className="flex max-h-32 shrink-0 flex-wrap gap-2 overflow-y-auto px-5 py-2.5">
              {draft.attachments.map((a, i) => (
                <li key={`${a.name}${i}`} className="flex h-12 items-center gap-2.5 rounded-xl bg-panel-2 pl-3 pr-1.5">
                  <FileText className="size-4 shrink-0 text-accent-ink" />
                  <span className="min-w-0 leading-tight">
                    <span className="block max-w-48 truncate text-[12.5px] font-medium">{a.name}</span>
                    <span className="block text-[11.5px] text-text-3">{size(bytes(a))}</span>
                  </span>
                  <IconBtn label={`Remove ${a.name}`} tip={false} size="sm" onClick={() => update({ attachments: draft.attachments.filter((_, j) => j !== i) })}><X className="size-3.5" /></IconBtn>
                </li>
              ))}
            </ul>
          )}
          {link !== null && (
            <form className="flex shrink-0 gap-2 px-5 py-2" onSubmit={(e) => (e.preventDefault(), addLink())}>
              <input autoFocus aria-label="Web address" placeholder="Web address for the selected text" value={link} onChange={(e) => setLink(e.target.value)} className={inputCls} />
              <Btn type="submit" variant="primary">Add link</Btn>
            </form>
          )}
          {problem && <p role="alert" className="mx-5 mb-1 rounded-[10px] bg-danger/10 px-3 py-2 text-danger">{problem}</p>}
          <div role="toolbar" aria-label="Formatting" className="mx-4 flex shrink-0 items-center gap-0.5" onMouseDown={(e) => e.preventDefault()}>
            <IconBtn label="Bold" shortcut="Mod-b" onClick={() => format('bold')}><Bold className="size-4" /></IconBtn>
            <IconBtn label="Italic" shortcut="Mod-i" onClick={() => format('italic')}><Italic className="size-4" /></IconBtn>
            <IconBtn label="Underline" shortcut="Mod-u" onClick={() => format('underline')}><Underline className="size-4" /></IconBtn>
            <span aria-hidden className="mx-1.5 h-4 w-px bg-border" />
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
          <footer className="mt-1.5 flex shrink-0 flex-wrap items-center gap-1 border-t border-border px-4 py-3">
            <Btn variant="primary" className="rounded-r-none !px-4" onClick={() => void send(null)}><Send className="size-3.5" /> Send</Btn>
            <Menu>
              <MenuTrigger asChild><Btn variant="primary" aria-label="Send later" className="-ml-[3px] rounded-l-none !px-1.5"><ChevronDown className="size-4" /></Btn></MenuTrigger>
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
              <form className="ml-1 flex items-center gap-1" onSubmit={(e) => (e.preventDefault(), void send(Math.floor(new Date(at).getTime() / 1000)))}>
                <input type="datetime-local" aria-label="Send at" value={at} onChange={(e) => setAt(e.target.value)} className={cx(inputCls, '!w-48')} />
                <Btn type="submit">Schedule</Btn>
                <IconBtn label="Don't schedule" tip={false} onClick={() => setAt('')}><X className="size-3.5" /></IconBtn>
              </form>
            )}
            {draft.remind_days && !at && <span className="ml-2 text-[12px] text-text-3">Reminds you after {draft.remind_days === 1 ? '1 day' : `${draft.remind_days} days`}</span>}
            <div className="flex-1" />
            {templates.length > 0 && (
              <Menu>
                <MenuTrigger asChild><Btn variant="ghost">Templates</Btn></MenuTrigger>
                <MenuContent>
                  {templates.map((t) => (
                    <MenuItem key={t.name} onSelect={() => format('insertText', t.body)}>{t.name}</MenuItem>
                  ))}
                </MenuContent>
              </Menu>
            )}
            <label className="inline-flex size-8 cursor-default items-center justify-center rounded-lg text-text-2 focus-within:outline-2 focus-within:outline-accent hover:bg-hover hover:text-text" title="Attach files">
              <Paperclip className="size-4" />
              <input type="file" multiple aria-label="Attach files" className="sr-only" onChange={(e) => void attach(e.target.files).then(() => (e.target.value = ''))} />
            </label>
            <IconBtn label="Discard" onClick={() => void discard()}><Trash2 className="size-4" /></IconBtn>
          </footer>
          {dropping && (
            <div className="pointer-events-none absolute inset-3 z-20 flex items-center justify-center rounded-xl border-2 border-dashed border-accent bg-elev/90 text-[15px] font-semibold text-accent-ink">Drop files to attach them</div>
          )}
        </div>
      </div>
    </>
  )
}
