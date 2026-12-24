import { useState, type ReactNode } from 'react'
import { X } from 'lucide-react'
import { api } from '../lib/ipc'
import { address, person, recipients, splitRecipients, validRecipient } from '../lib/mail'
import { Avatar, cx } from '../ui'

/** One line of people: those that are finished are chips, and what is being typed is still text. */
export function Recipients({ label, value, onChange, autoFocus, children }: { label: string; value: string; onChange: (v: string) => void; autoFocus?: boolean; children?: ReactNode }) {
  const [done, setDone] = useState(() => recipients(value))
  const [typing, setTyping] = useState('')
  const [found, setFound] = useState<[string, string][]>([])
  const [at, setAt] = useState(0)

  // Text that was never finished with a comma still counts as a recipient.
  const change = (next: string[], text: string) => {
    setDone(next)
    setTyping(text)
    onChange([...next, text.trim()].filter(Boolean).join(', '))
  }
  const finish = () => typing.trim() && change([...done, ...recipients(typing)], '')
  const choose = ([addr, name]: [string, string]) => {
    change([...done, person(name === addr ? '' : name, addr)], '')
    setFound([])
  }
  const type = (text: string) => {
    const split = splitRecipients(text)
    // The space after a comma isn't the start of the next one.
    change([...done, ...split.done], split.done.length ? split.typing.trimStart() : text)
    setAt(0)
    const last = split.typing.trim()
    if (!last) return setFound([])
    void api.contacts(last).then((c) => setFound(c.filter(([addr]) => !done.some((d) => address(d) === addr.toLowerCase())).slice(0, 6)))
  }

  return (
    <div className="relative flex items-start gap-3 border-b border-border px-5 py-1.5 focus-within:border-accent">
      <span className="flex h-7 w-10 shrink-0 items-center text-text-3">{label}</span>
      <div className="flex max-h-24 min-w-0 flex-1 flex-wrap items-center gap-1 overflow-y-auto">
        {done.map((r, i) => {
          const name = r.includes('<') ? r.slice(0, r.lastIndexOf('<')).replace(/"/g, '').trim() : ''
          const ok = validRecipient(r)
          return (
            <span key={`${r}${i}`} title={ok ? address(r) : 'This doesn’t look like an email address'} className={cx('flex h-7 max-w-full items-center gap-1.5 rounded-lg pl-1 pr-1 text-[12.5px]', ok ? 'bg-hover' : 'bg-danger/10 text-danger')}>
              <Avatar name={name} addr={address(r)} size={20} />
              <span className="truncate">{name || address(r)}</span>
              {!ok && <span className="sr-only">is not an email address</span>}
              <button type="button" aria-label={`Remove ${name || address(r)}`} onClick={() => change(done.filter((_, j) => j !== i), typing)} className="rounded p-0.5 opacity-60 hover:bg-active hover:opacity-100"><X className="size-3" /></button>
            </span>
          )
        })}
        <input
          autoFocus={autoFocus}
          aria-label={label}
          value={typing}
          spellCheck={false}
          onChange={(e) => type(e.target.value)}
          onBlur={() => (finish(), setFound([]))}
          onKeyDown={(e) => {
            if (e.key === 'Backspace' && !typing && done.length) return (e.preventDefault(), change(done.slice(0, -1), ''))
            if (e.key === 'Enter' && !(e.ctrlKey || e.metaKey) && !found.length) return (e.preventDefault(), void finish())
            if (!found.length) return
            if (e.key === 'ArrowDown') (e.preventDefault(), setAt((at + 1) % found.length))
            else if (e.key === 'ArrowUp') (e.preventDefault(), setAt((at + found.length - 1) % found.length))
            else if ((e.key === 'Enter' && !(e.ctrlKey || e.metaKey)) || e.key === 'Tab') (e.preventDefault(), choose(found[at]!))
            else if (e.key === 'Escape') (e.stopPropagation(), setFound([]))
          }}
          className="h-7 min-w-24 flex-1 bg-transparent !outline-none"
        />
      </div>
      {children}
      {found.length > 0 && (
        <ul role="listbox" className="absolute left-16 top-full z-10 min-w-72 rounded-xl bg-elev p-1 shadow-[var(--shadow-pop)]">
          {found.map((c, i) => (
            <li key={c[0]} role="option" aria-selected={i === at}>
              <button type="button" className={cx('flex w-full items-center gap-2.5 rounded-lg px-2 py-1.5 text-left', i === at && 'bg-hover')} onMouseMove={() => setAt(i)} onMouseDown={(e) => (e.preventDefault(), choose(c))}>
                <Avatar name={c[1]} addr={c[0]} size={26} />
                <span className="truncate font-medium">{c[1] || c[0]}</span>
                {c[1] && <span className="truncate text-text-3">{c[0]}</span>}
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  )
}
