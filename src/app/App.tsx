import { useEffect, useState } from 'react'
import { listen } from '@tauri-apps/api/event'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { CalendarDays, Mail, Minus, Search, Settings2, Square, SquarePen, X } from 'lucide-react'
import { api } from '../lib/ipc'
import { Btn, IconBtn, TooltipProvider, cx } from '../ui'
import { attempt, composeLink, defineCommands, reload, reloadAll, reloadCalendars, search, startUpdate } from './actions'
import { handleKeydown, runCommand } from './commands'
import { dismissToast, get, set, useApp } from './store'
import { startTheme } from './theme'
import { Sidebar } from './Sidebar'
import { MessageList } from './MessageList'
import { Reader } from './Reader'
import { Composer } from './Composer'
import { CalendarView } from './CalendarView'
import { AddAccount } from './AddAccount'
import { SettingsDialog } from './Settings'
import { Rules } from './Rules'
import { Palette, Shortcuts } from './Palette'
import { Dialogs } from './Dialogs'

defineCommands()

type EngineEvent =
  | { kind: 'changed' }
  | { kind: 'calendar-changed' }
  | { kind: 'status'; account: number; state: string; error: string }
  | { kind: 'new-mail' | 'reminder' }

/** Listens for the engine; many changes in a moment become one reload. */
function connect() {
  let queued = 0
  const unlisten = [
    listen<EngineEvent>('engine', ({ payload }) => {
      if (payload.kind === 'changed') {
        if (!queued) queued = window.setTimeout(() => ((queued = 0), void reloadAll()), 120)
      } else if (payload.kind === 'calendar-changed') void reloadCalendars()
      else if (payload.kind === 'status') set((s) => ({ status: { ...s.status, [payload.account]: { state: payload.state, error: payload.error } } }))
    }),
    listen<string>('compose', ({ payload }) => composeLink(payload)),
  ]
  return () => unlisten.forEach((u) => void u.then((stop) => stop()))
}

async function start() {
  await attempt(async () => {
    const s = await api.startup()
    set({ version: s.version, accounts: s.accounts, settings: s.settings, keyring: s.keyring, autostart: s.autostart })
    await Promise.all([reloadAll(), reloadCalendars()])
    set({ ready: true, panel: s.accounts.length ? null : 'add-account' })
    if (s.compose) composeLink(s.compose)
    void startUpdate(true)
  })
}

/** `welcome`: the first run has nothing to switch between or search yet. */
function TitleBar({ welcome }: { welcome: boolean }) {
  const mode = useApp((s) => s.mode)
  const query = useApp((s) => s.query)
  const update = useApp((s) => s.update)
  const [maximized, setMaximized] = useState(false)
  useEffect(() => {
    const window_ = getCurrentWindow()
    const check = () => void window_.isMaximized().then(setMaximized).catch(() => {})
    check()
    window.addEventListener('resize', check)
    return () => window.removeEventListener('resize', check)
  }, [])
  return (
    <header data-tauri-drag-region className="flex h-12 shrink-0 items-center gap-2 border-b border-border bg-workspace pl-3 pr-1.5">
      {welcome ? (
        <div data-tauri-drag-region className="h-full flex-1" />
      ) : (
        <>
          <div role="tablist" aria-label="Section" className="flex gap-0.5 rounded-lg bg-hover p-0.5">
            {([['mail', 'Mail', Mail], ['calendar', 'Calendar', CalendarDays]] as const).map(([id, label, Icon]) => (
              <button key={id} role="tab" aria-selected={mode === id} onClick={() => set({ mode: id })} className={cx('flex h-7 items-center gap-1.5 rounded-md px-2.5 text-[12.5px] font-medium', mode === id ? 'bg-panel shadow-[0_1px_2px_rgb(0_0_0/0.1)]' : 'text-text-2')}>
                <Icon className="size-3.5" />
                {label}
              </button>
            ))}
          </div>
          <Btn variant="primary" size="sm" onClick={() => void runCommand('compose')}>
            <SquarePen className="size-3.5" /> New message
          </Btn>
          <div data-tauri-drag-region className="h-full flex-1" />
          <label className="flex h-8 w-[clamp(180px,34vw,440px)] items-center gap-2 rounded-lg border border-border bg-panel px-2.5 focus-within:border-accent">
            <Search className="size-3.5 shrink-0 text-text-3" />
            <input
              id="search"
              value={query}
              onChange={(e) => (set({ mode: 'mail' }), search(e.target.value))}
              onKeyDown={(e) => {
                if (e.key === 'Escape') (search(''), e.currentTarget.blur())
                if (e.key === 'Enter' || e.key === 'ArrowDown') e.currentTarget.blur()
              }}
              placeholder="Search mail  (from: to: subject: has:attachment before: after:)"
              aria-label="Search mail"
              spellCheck={false}
              className="min-w-0 flex-1 bg-transparent text-[13px] outline-none placeholder:text-text-3"
            />
          </label>
          <div data-tauri-drag-region className="h-full flex-1" />
        </>
      )}
      {update && update.state !== 'none' && (
        <Btn size="sm" variant="soft" title={update.note ?? undefined} onClick={() => (update.state === 'notify' ? set({ panel: 'settings', settingsTab: 'updates' }) : void attempt(() => api.updateApply()))}>
          {update.state === 'restart' ? 'Restart to update' : update.state === 'install' ? `Install ${update.version}` : `${update.version} available`}
        </Btn>
      )}
      {!welcome && (
        <IconBtn label="Settings" shortcut="Mod-," onClick={() => set({ panel: 'settings', settingsTab: 'general' })}>
          <Settings2 className="size-4" />
        </IconBtn>
      )}
      <div className="flex items-center gap-0.5">
        <IconBtn label="Minimise" tip={false} onClick={() => void getCurrentWindow().minimize()}>
          <Minus className="size-4" />
        </IconBtn>
        <IconBtn label={maximized ? 'Restore window' : 'Maximise'} tip={false} onClick={() => void getCurrentWindow().toggleMaximize()}>
          <Square className="size-3.5" />
        </IconBtn>
        <IconBtn label="Close window" tip={false} className="hover:bg-danger-strong hover:text-white" onClick={() => void getCurrentWindow().close()}>
          <X className="size-4" />
        </IconBtn>
      </div>
    </header>
  )
}

function Toasts() {
  const toasts = useApp((s) => s.toasts)
  return (
    <div role="status" className="pointer-events-none fixed bottom-4 left-4 z-[120] flex flex-col items-start gap-2">
      {toasts.map((t) => (
        <div key={t.id} className="pop-in pointer-events-auto flex max-w-[min(520px,45vw)] break-words [overflow-wrap:anywhere] items-center gap-3 rounded-xl bg-[#1c1c22] py-2 pl-4 pr-2 text-[13px] text-white shadow-lg dark:bg-[#f0f0f3] dark:text-[#18181b]">
          <span>{t.text}</span>
          {t.action && (
            <button className="rounded-md px-2 py-1 font-semibold underline-offset-2 hover:underline" onClick={() => (dismissToast(t.id), void t.action!.run())}>
              {t.action.label}
            </button>
          )}
          <button aria-label="Dismiss" className="rounded-md p-1 opacity-60 hover:opacity-100" onClick={() => dismissToast(t.id)}>
            <X className="size-3.5" />
          </button>
        </div>
      ))}
    </div>
  )
}

export function App() {
  const ready = useApp((s) => s.ready)
  const mode = useApp((s) => s.mode)
  const panel = useApp((s) => s.panel)
  const composing = useApp((s) => s.composing)
  const firstRun = useApp((s) => !s.accounts.length)
  const welcome = ready && firstRun && panel === 'add-account'

  useEffect(() => {
    startTheme()
    const disconnect = connect()
    void start()
    window.addEventListener('keydown', handleKeydown)
    // Reading a day's mail may cross midnight; dates and due items are refreshed now and then.
    const timer = window.setInterval(() => get().ready && void reload(), 60_000)
    const daily = window.setInterval(() => void startUpdate(true), 6 * 3_600_000)
    return () => {
      disconnect()
      window.removeEventListener('keydown', handleKeydown)
      window.clearInterval(timer)
      window.clearInterval(daily)
    }
  }, [])

  return (
    <TooltipProvider>
      <div className="flex h-full flex-col bg-bg text-[13px] text-text">
        <TitleBar welcome={welcome} />
        <main className="flex min-h-0 flex-1">
          {welcome ? (
            <AddAccount page />
          ) : (
            <>
              <Sidebar />
              {!ready ? null : mode === 'calendar' ? (
                <CalendarView />
              ) : (
                <>
                  <MessageList />
                  <Reader />
                </>
              )}
            </>
          )}
        </main>
      </div>
      {composing && <Composer initial={composing} />}
      {panel === 'add-account' && !welcome && <AddAccount />}
      {panel === 'settings' && <SettingsDialog />}
      {panel === 'rules' && <Rules />}
      {panel === 'palette' && <Palette />}
      {panel === 'shortcuts' && <Shortcuts />}
      <Dialogs />
      <Toasts />
    </TooltipProvider>
  )
}
