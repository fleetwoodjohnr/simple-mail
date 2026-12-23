import { useState } from 'react'
import { Dialog } from 'radix-ui'
import { Kbd, Modal, cx } from '../ui'
import { allCommands, available, formatShortcut, runCommand } from './commands'
import { set } from './store'

export function Palette() {
  const [query, setQuery] = useState('')
  const [at, setAt] = useState(0)
  const words = query.toLowerCase().split(/\s+/)
  const found = allCommands().filter((c) => c.id !== 'palette' && available(c) && words.every((w) => c.label.toLowerCase().includes(w)))
  const run = (id: string) => {
    set({ panel: null })
    // After the dialog has gone, so that focus lands where the command puts it.
    setTimeout(() => void runCommand(id), 30)
  }
  return (
    <Dialog.Root open onOpenChange={(o) => !o && set({ panel: null })}>
      <Dialog.Portal>
        <Dialog.Overlay className="fade-in fixed inset-0 z-[80] bg-black/20" />
        <Dialog.Content aria-describedby={undefined} className="pop-in fixed left-1/2 top-24 z-[81] w-[min(520px,calc(100vw-32px))] -translate-x-1/2 overflow-hidden rounded-2xl border border-border bg-elev text-text shadow-[var(--shadow-pop)]">
          <Dialog.Title className="sr-only">Command palette</Dialog.Title>
          <input
            autoFocus
            aria-label="Type a command"
            placeholder="Type a command"
            value={query}
            onChange={(e) => (setQuery(e.target.value), setAt(0))}
            onKeyDown={(e) => {
              if (e.key === 'ArrowDown') (e.preventDefault(), setAt(Math.min(at + 1, found.length - 1)))
              else if (e.key === 'ArrowUp') (e.preventDefault(), setAt(Math.max(at - 1, 0)))
              else if (e.key === 'Enter' && found[at]) (e.preventDefault(), run(found[at].id))
            }}
            className="h-11 w-full border-b border-border bg-transparent px-4 text-[14px] outline-none"
          />
          <ul role="listbox" className="max-h-80 overflow-y-auto p-1">
            {found.map((c, i) => (
              <li key={c.id} role="option" aria-selected={i === at} ref={i === at ? (el) => el?.scrollIntoView({ block: 'nearest' }) : undefined}>
                <button onMouseMove={() => setAt(i)} onClick={() => run(c.id)} className={cx('flex w-full items-center rounded-lg px-3 py-1.5 text-left text-[13px]', i === at && 'bg-hover')}>
                  <span className="flex-1">{c.label}</span>
                  {c.keys && <Kbd>{formatShortcut(c.keys)}</Kbd>}
                </button>
              </li>
            ))}
            {!found.length && <li className="px-3 py-2 text-text-3">No command matches</li>}
          </ul>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  )
}

export function Shortcuts() {
  return (
    <Modal open width={520} onOpenChange={(o) => !o && set({ panel: null })} title="Keyboard shortcuts">
      <ul className="columns-2 gap-6">
        {allCommands()
          .filter((c) => c.keys)
          .map((c) => (
            <li key={c.id} className="flex break-inside-avoid items-center justify-between gap-3 py-1">
              <span>{c.label}</span>
              <Kbd>{formatShortcut(c.keys)}</Kbd>
            </li>
          ))}
      </ul>
    </Modal>
  )
}
