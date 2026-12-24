import { useState } from 'react'
import { api, type Account } from '../lib/ipc'
import { Btn, Field, Modal, Select, Switch, cx, inputCls } from '../ui'
import { ACCENTS } from './accents'
import { attempt, reloadAccounts, reloadCalendars, saveSettings as save, savedViews, setDensity, show, startUpdate } from './actions'
import { get, set, toast, useApp, type Density } from './store'
import { applyAccent, applyTheme, type ThemePref } from './theme'

function Row({ label, hint, children }: { label: string; hint?: string; children: React.ReactNode }) {
  return (
    <div className="flex items-center justify-between gap-4 border-b border-border py-2.5 last:border-0">
      <div>
        <div className="font-medium">{label}</div>
        {hint && <div className="text-[12px] text-text-3">{hint}</div>}
      </div>
      {children}
    </div>
  )
}

function General() {
  const s = useApp((st) => st.settings)!
  const theme = useApp((st) => st.theme)
  const accent = useApp((st) => st.accent)
  const density = useApp((st) => st.density)
  const autostart = useApp((st) => st.autostart)
  return (
    <>
      <Row label="Appearance">
        <Select aria-label="Appearance" value={theme} onChange={(e) => applyTheme(e.target.value as ThemePref)}>
          <option value="system">Match the system</option>
          <option value="light">Light</option>
          <option value="dark">Dark</option>
        </Select>
      </Row>
      <Row label="Message list" hint="Compact fits about half as many again">
        <Select aria-label="Message list" value={density} onChange={(e) => setDensity(e.target.value as Density)}>
          <option value="spacious">Spacious</option>
          <option value="compact">Compact</option>
        </Select>
      </Row>
      <Row label="Accent color">
        <div role="radiogroup" aria-label="Accent color" className="flex gap-1.5">
          {ACCENTS.map((a) => (
            <button key={a.id} role="radio" aria-checked={accent === a.id} aria-label={a.label} title={a.label} onClick={() => applyAccent(a.id)} style={{ background: a.color }} className={cx('size-6 rounded-full', accent === a.id && 'ring-2 ring-text ring-offset-2 ring-offset-elev')} />
          ))}
        </div>
      </Row>
      <Row label="Start when you log in" hint="Starts hidden, so mail arrives without opening a window">
        <Switch label="Start when you log in" checked={autostart} onChange={(v) => void attempt(async () => (await api.setAutostart(v), set({ autostart: v })))} />
      </Row>
      <Row label="Keep running when the window is closed">
        <Switch label="Keep running when closed" checked={s.background} onChange={(v) => void save({ background: v })} />
      </Row>
      <Row label="Notify about new mail">
        <Switch label="Notify about new mail" checked={s.notifications} onChange={(v) => void save({ notifications: v })} />
      </Row>
      <Row label="Keep whole messages for" hint="Older ones are downloaded when you open them">
        <Select aria-label="Keep whole messages for" value={s.download_days} onChange={(e) => void save({ download_days: Number(e.target.value) })}>
          <option value={30}>30 days</option>
          <option value={90}>3 months</option>
          <option value={365}>1 year</option>
          <option value={1095}>3 years</option>
          <option value={0}>Everything</option>
        </Select>
      </Row>
      <Row label="Undo send">
        <Select aria-label="Undo send" value={s.undo_send_seconds} onChange={(e) => void save({ undo_send_seconds: Number(e.target.value) })}>
          {[0, 5, 10, 20, 30].map((n) => <option key={n} value={n}>{n ? `${n} seconds` : 'Off'}</option>)}
        </Select>
      </Row>
      <Row label="Open email links with Simple Mail">
        <Btn onClick={() => void attempt(async () => (await api.setDefaultMail(), toast('Simple Mail now opens email links')))}>Make default</Btn>
      </Row>
    </>
  )
}

/** Its views go with an account. Another one may get its number, and should then start with a view. */
const forget = (id: number) => {
  if (get().account === id) show('inbox')
  return save({ views: savedViews().filter((v) => v.account !== id), views_seeded: get().settings!.views_seeded.filter((a) => a !== id) })
}

function AccountRow({ account }: { account: Account }) {
  const [form, setForm] = useState({ name: account.name, color: account.color, signature: account.signature })
  const [removing, setRemoving] = useState(false)
  const changed = form.name !== account.name || form.color !== account.color || form.signature !== account.signature
  return (
    <div className="mb-3 space-y-2 rounded-xl border border-border p-3">
      <div className="flex items-center gap-2">
        <input type="color" aria-label="Account color" value={form.color} onChange={(e) => setForm({ ...form, color: e.target.value })} className="size-6 rounded border-0 bg-transparent p-0" />
        <span className="flex-1 truncate font-semibold select-text">{account.email}</span>
        <span className="text-[12px] text-text-3">{account.imap.host}</span>
      </div>
      <Field label="Your name"><input value={form.name} onChange={(e) => setForm({ ...form, name: e.target.value })} className={inputCls} /></Field>
      <Field label="Signature"><textarea rows={3} value={form.signature} onChange={(e) => setForm({ ...form, signature: e.target.value })} className={cx(inputCls, 'h-auto py-1.5')} /></Field>
      <div className="flex justify-end gap-2">
        {removing ? (
          <>
            <span className="mr-auto text-[12px] text-text-2">Removes its mail from this computer. Nothing is deleted on the server.</span>
            <Btn size="sm" onClick={() => setRemoving(false)}>Keep</Btn>
            <Btn size="sm" variant="danger" onClick={() => void attempt(async () => (await api.removeAccount(account.id), await forget(account.id), await reloadAccounts(), await reloadCalendars()))}>Remove</Btn>
          </>
        ) : (
          <>
            <Btn size="sm" variant="ghost" className="mr-auto text-danger" onClick={() => setRemoving(true)}>Remove account</Btn>
            <Btn size="sm" variant="primary" disabled={!changed} onClick={() => void attempt(async () => (await api.updateAccount(account.id, form.name, form.color, form.signature), await reloadAccounts()))}>Save</Btn>
          </>
        )}
      </div>
    </div>
  )
}

function Accounts() {
  const accounts = useApp((s) => s.accounts)
  return (
    <>
      {accounts.map((a) => <AccountRow key={a.id} account={a} />)}
      <Btn onClick={() => set({ panel: 'add-account' })}>Add an account</Btn>
    </>
  )
}

function Privacy() {
  const s = useApp((st) => st.settings)!
  const keyring = useApp((st) => st.keyring)
  return (
    <>
      <Row label="Always load remote pictures" hint="Senders can then tell when and where you opened a message">
        <Switch label="Always load remote pictures" checked={s.images} onChange={(v) => void save({ images: v })} />
      </Row>
      <Row label="Encryption" hint={keyring ? 'Your mail is encrypted; the key and your passwords are in the system keyring.' : 'No system keyring was found: the key is in a file only you can read. Installing a keyring is safer.'}>
        <span />
      </Row>
      <h3 className="mt-3 font-semibold">Senders whose pictures load</h3>
      {!s.image_senders.length && <p className="text-[12px] text-text-3">None yet.</p>}
      {s.image_senders.map((address) => (
        <Row key={address} label={address}>
          <Btn size="sm" variant="ghost" onClick={() => void save({ image_senders: s.image_senders.filter((a) => a !== address) })}>Remove</Btn>
        </Row>
      ))}
    </>
  )
}

function Templates() {
  const templates = useApp((s) => s.settings!.templates)
  const [list, setList] = useState(templates)
  const change = (i: number, part: Partial<(typeof list)[number]>) => setList(list.map((t, j) => (j === i ? { ...t, ...part } : t)))
  return (
    <>
      <p className="mb-2 text-[12px] text-text-3">Text you send often. Insert it from the composer.</p>
      {list.map((t, i) => (
        <div key={i} className="mb-3 space-y-2 rounded-xl border border-border p-3">
          <input aria-label="Template name" placeholder="Name" value={t.name} onChange={(e) => change(i, { name: e.target.value })} className={inputCls} />
          <textarea aria-label="Template text" rows={3} value={t.body} onChange={(e) => change(i, { body: e.target.value })} className={cx(inputCls, 'h-auto py-1.5')} />
          <Btn size="sm" variant="ghost" onClick={() => setList(list.filter((_, j) => j !== i))}>Delete</Btn>
        </div>
      ))}
      <div className="flex gap-2">
        <Btn onClick={() => setList([...list, { name: '', body: '' }])}>New template</Btn>
        <Btn variant="primary" onClick={() => void save({ templates: list.filter((t) => t.name.trim()) }).then(() => toast('Templates saved'))}>Save</Btn>
      </div>
    </>
  )
}

function Calendars() {
  const calendars = useApp((s) => s.calendars)
  const accounts = useApp((s) => s.accounts)
  const s = useApp((st) => st.settings)!
  const [local, setLocal] = useState('')
  const [sub, setSub] = useState({ url: '', name: '' })
  const [dav, setDav] = useState({ url: '', user: '', password: '' })
  const [google, setGoogle] = useState({ id: s.google_client, secret: s.google_secret })
  const [busy, setBusy] = useState(false)
  const run = (work: () => Promise<unknown>, done: string) => {
    setBusy(true)
    void attempt(async () => {
      await work()
      await reloadCalendars()
      toast(done)
    }).finally(() => setBusy(false))
  }
  const gmail = accounts.filter((a) => a.provider === 'google')
  return (
    <div className="space-y-4">
      <div>
        {calendars.map((c) => (
          <div key={c.id} className="flex items-center gap-2 border-b border-border py-1.5">
            <input type="color" aria-label={`Color of ${c.name}`} value={c.color || '#206be3'} onChange={(e) => run(() => api.setCalendar(c.id, c.name, e.target.value, c.enabled), 'Saved')} className="size-5 border-0 bg-transparent p-0" />
            <span className="min-w-0 flex-1 truncate">
              {c.name}
              <span className="ml-2 text-[11.5px] text-text-3">{c.readonly ? 'read-only' : c.kind === 'local' ? 'on this computer' : ''}</span>
              {c.error && <span className="block text-[11.5px] text-danger">{c.error}</span>}
            </span>
            <Btn size="sm" variant="ghost" onClick={() => run(() => api.removeCalendar(c.id), 'Calendar removed')}>Remove</Btn>
          </div>
        ))}
        {!calendars.length && <p className="text-text-3">No calendars yet.</p>}
      </div>
      <form className="flex gap-2" onSubmit={(e) => (e.preventDefault(), run(async () => (await api.addLocalCalendar(local), setLocal('')), 'Calendar added'))}>
        <input aria-label="New calendar name" placeholder="New calendar on this computer" value={local} onChange={(e) => setLocal(e.target.value)} className={inputCls} />
        <Btn type="submit" disabled={busy || !local.trim()}>Add</Btn>
      </form>
      <form className="space-y-2" onSubmit={(e) => (e.preventDefault(), run(() => api.subscribeCalendar(sub.url.trim(), sub.name.trim() || 'Subscribed calendar'), 'Subscribed'))}>
        <h3 className="font-semibold">Subscribe to an address (read-only)</h3>
        <p className="text-[12px] text-text-3">For Google Calendar without sign-in: Google Calendar settings, your calendar, “Secret address in iCal format”.</p>
        <input aria-label="iCal address" placeholder="https://…/basic.ics" value={sub.url} onChange={(e) => setSub({ ...sub, url: e.target.value })} className={inputCls} />
        <div className="flex gap-2">
          <input aria-label="Name" placeholder="Name" value={sub.name} onChange={(e) => setSub({ ...sub, name: e.target.value })} className={inputCls} />
          <Btn type="submit" disabled={busy || !sub.url}>Subscribe</Btn>
        </div>
      </form>
      <form className="space-y-2" onSubmit={(e) => (e.preventDefault(), run(async () => { if (!(await api.addDavCalendars(dav.url.trim(), dav.user, dav.password))) throw new Error('No calendars were found there') }, 'Calendars added'))}>
        <h3 className="font-semibold">CalDAV server</h3>
        <input aria-label="Server address" placeholder="https://dav.example.com" value={dav.url} onChange={(e) => setDav({ ...dav, url: e.target.value })} className={inputCls} />
        <div className="flex gap-2">
          <input aria-label="User name" placeholder="User name" value={dav.user} onChange={(e) => setDav({ ...dav, user: e.target.value })} className={inputCls} />
          <input aria-label="Password" type="password" placeholder="Password" value={dav.password} onChange={(e) => setDav({ ...dav, password: e.target.value })} className={inputCls} />
          <Btn type="submit" disabled={busy || !dav.url || !dav.user}>Add</Btn>
        </div>
      </form>
      {gmail.length > 0 && (
        <div className="space-y-2">
          <h3 className="font-semibold">Google Calendar, two-way</h3>
          <p className="text-[12px] leading-relaxed text-text-3">
            Needs your own Google client ID: in Google Cloud Console, create a project, enable the “CalDAV API”, set up the consent screen and publish it “In production” (left in “Testing”, Google ends the sign-in after 7 days), then create an OAuth client of type “Desktop app”. Google will warn that the app is unverified.
          </p>
          <input aria-label="Google client ID" placeholder="Client ID" value={google.id} onChange={(e) => setGoogle({ ...google, id: e.target.value })} className={inputCls} />
          <input aria-label="Google client secret" placeholder="Client secret" value={google.secret} onChange={(e) => setGoogle({ ...google, secret: e.target.value })} className={inputCls} />
          {gmail.map((a) => (
            <Btn key={a.id} disabled={busy || !google.id.trim()} onClick={() => run(async () => (await save({ google_client: google.id.trim(), google_secret: google.secret.trim() }), await api.connectGoogleCalendar(a.id)), 'Google Calendar connected')}>
              Connect {a.email}
            </Btn>
          ))}
        </div>
      )}
    </div>
  )
}

function SignIn() {
  const s = useApp((st) => st.settings)!
  return (
    <Field label="Microsoft application (client) ID" hint="From your app registration in Microsoft Entra. Used for Outlook and Microsoft 365 accounts.">
      <input defaultValue={s.microsoft_client} onBlur={(e) => void save({ microsoft_client: e.target.value.trim() })} className={inputCls} />
    </Field>
  )
}

function Updates() {
  const s = useApp((st) => st.settings)!
  const version = useApp((st) => st.version)
  const update = useApp((st) => st.update)
  return (
    <>
      <Row label={`Simple Mail ${version}`} hint={update?.note ?? (update && update.state !== 'none' ? `Version ${update.version} is available` : 'Updates are signed and checked before they are installed')}>
        <Btn onClick={() => void startUpdate(false)}>Check now</Btn>
      </Row>
      <Row label="Check for updates automatically">
        <Switch label="Check for updates automatically" checked={s.updates} onChange={(v) => void save({ updates: v })} />
      </Row>
      {(update?.state === 'install' || update?.state === 'restart') && (
        <Btn variant="primary" className="mt-3" onClick={() => void attempt(() => api.updateApply())}>
          {update.state === 'restart' ? 'Restart to update' : `Install ${update.version}`}
        </Btn>
      )}
    </>
  )
}

const TABS = [
  ['general', 'General', General],
  ['accounts', 'Accounts', Accounts],
  ['privacy', 'Privacy', Privacy],
  ['templates', 'Templates', Templates],
  ['calendars', 'Calendars', Calendars],
  ['signin', 'Sign-in', SignIn],
  ['updates', 'Updates', Updates],
] as const

export function SettingsDialog() {
  const tab = useApp((s) => s.settingsTab)
  const ready = useApp((s) => !!s.settings)
  const Panel = TABS.find((t) => t[0] === tab)?.[2] ?? General
  return (
    <Modal open width={700} onOpenChange={(o) => !o && set({ panel: null })} title="Settings">
      <div className="flex min-h-[420px] gap-4">
        <div role="tablist" aria-orientation="vertical" className="flex w-32 shrink-0 flex-col gap-0.5">
          {TABS.map(([id, label]) => (
            <button key={id} role="tab" aria-selected={tab === id} onClick={() => set({ settingsTab: id })} className={cx('h-8 rounded-lg px-2.5 text-left', tab === id ? 'bg-accent-soft font-semibold text-accent-ink' : 'text-text-2 hover:bg-hover')}>
              {label}
            </button>
          ))}
        </div>
        <div className="min-w-0 flex-1">{ready && <Panel />}</div>
      </div>
    </Modal>
  )
}
