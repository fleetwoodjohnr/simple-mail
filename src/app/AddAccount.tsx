import { useState, type CSSProperties } from 'react'
import { ArrowLeft, AtSign, CalendarDays, Check, ExternalLink, Eye, EyeOff, Lock, Search, TriangleAlert, Wand2 } from 'lucide-react'
import icon from '../../src-tauri/icons/icon.svg'
import { api, errorMessage, type Account } from '../lib/ipc'
import { appPasswordNote } from '../lib/mail'
import { Btn, Field, IconBtn, Modal, cx, inputCls } from '../ui'
import { attempt, reloadAccounts, reloadCalendars } from './actions'
import { get, set, useApp } from './store'

interface Step { text: string; link?: [label: string, url: string] }
interface Provider { id: string; label: string; mark: string; color: string; how: string; password: string; steps: Step[] }

const paste = 'Paste it here.'
const PROVIDERS: Provider[] = [
  { id: 'google', label: 'Gmail', mark: 'G', color: '#d93025', how: 'App password', password: 'App password', steps: [
    { text: 'Turn on 2-Step Verification, if it isn’t on already.', link: ['Open Google security', 'https://myaccount.google.com/signinoptions/two-step-verification'] },
    { text: 'Create an app password and name it Simple Mail.', link: ['Create app password', 'https://myaccount.google.com/apppasswords'] },
    { text: 'Paste the 16 letters Google shows. Your normal Google password won’t work.' },
  ] },
  { id: 'outlook', label: 'Outlook.com', mark: 'O', color: '#0f6cbd', how: 'Microsoft sign-in', password: '', steps: [] },
  { id: 'microsoft365', label: 'Microsoft 365', mark: 'M', color: '#c43e1c', how: 'Work or school', password: '', steps: [] },
  { id: 'icloud', label: 'iCloud', mark: 'i', color: '#1d6fd6', how: 'App password', password: 'App-specific password', steps: [
    { text: 'Sign in to your Apple Account.', link: ['Open Apple Account', 'https://account.apple.com/account/manage'] },
    { text: 'Under Sign-In and Security, make an app-specific password.' },
    { text: paste },
  ] },
  { id: 'yahoo', label: 'Yahoo', mark: 'Y', color: '#6001d2', how: 'App password', password: 'App password', steps: [
    { text: 'Open Account security.', link: ['Open Yahoo security', 'https://login.yahoo.com/account/security'] },
    { text: 'Choose “Generate app password”.' },
    { text: paste },
  ] },
  { id: 'aol', label: 'AOL', mark: 'A', color: '#1f2937', how: 'App password', password: 'App password', steps: [
    { text: 'Open Account security.', link: ['Open AOL security', 'https://login.aol.com/account/security'] },
    { text: 'Choose “Generate app password”.' },
    { text: paste },
  ] },
  { id: 'fastmail', label: 'Fastmail', mark: 'F', color: '#0067b9', how: 'App password', password: 'App password', steps: [
    { text: 'Open Privacy & Security.', link: ['Open Fastmail settings', 'https://app.fastmail.com/settings/security'] },
    { text: 'Make a new app password for mail.' },
    { text: paste },
  ] },
  { id: 'zoho', label: 'Zoho', mark: 'Z', color: '#c8202f', how: 'App password', password: 'App password', steps: [
    { text: 'Turn on IMAP in Zoho Mail settings.' },
    { text: 'Make an app password.', link: ['Open Zoho security', 'https://accounts.zoho.com/home#security/app_password'] },
    { text: paste },
  ] },
  { id: 'gmx', label: 'GMX', mark: 'G', color: '#1c449b', how: 'Password', password: 'Password', steps: [
    { text: 'In GMX settings, turn on POP3 and IMAP access.' },
    { text: 'Enter your GMX password here.' },
  ] },
  { id: 'proton', label: 'Proton Mail', mark: 'P', color: '#5b3fe0', how: 'Through Bridge', password: 'Bridge password', steps: [
    { text: 'Install Proton Mail Bridge, start it and sign in.', link: ['Get Proton Bridge', 'https://proton.me/mail/bridge'] },
    { text: 'Copy the password Bridge shows for this account (not your Proton password).' },
  ] },
  { id: '', label: 'Other', mark: '', color: 'var(--accent)', how: 'Any IMAP server', password: 'Password', steps: [
    { text: 'Enter your address and password.' },
    { text: 'Simple Mail finds the server settings. Check them, then sign in.' },
  ] },
]

const REGISTER: Step[] = [
  { text: 'A personal account first needs a free Azure account (Microsoft asks for a card to check who you are).', link: ['Open Azure sign-up', 'https://azure.microsoft.com/free'] },
  { text: 'Open App registrations and choose New registration.', link: ['Open Microsoft Entra', 'https://entra.microsoft.com/#view/Microsoft_AAD_RegisteredApps/ApplicationsListBlade'] },
  { text: 'Name it Simple Mail. Account types: “Any Entra ID Tenant + Personal Microsoft accounts”.' },
  { text: 'Redirect URI: “Public client/native (mobile & desktop)”, http://localhost' },
  { text: 'Register, then paste the Application (client) ID here.' },
]
const SIGN_IN: Step[] = [
  { text: 'Press “Sign in with Microsoft”. Your browser opens Microsoft’s own page.' },
  { text: 'Approve, then come back here. Simple Mail never sees your password.' },
]

const FEATURES = [
  [Lock, 'Encrypted', 'Your mail stays on this computer'],
  [Search, 'Instant search', 'Works offline too'],
  [Wand2, 'Rules', 'Suggested from what you do'],
  [CalendarDays, 'Calendar', 'Invitations from your mail'],
] as const

const Mark = ({ p, large }: { p: Provider; large?: boolean }) => (
  <span aria-hidden className={cx('flex shrink-0 items-center justify-center rounded-xl font-semibold text-white', large ? 'size-12 text-[20px]' : 'size-9 text-[16px]')} style={{ background: p.color }}>
    {p.mark || <AtSign className={large ? 'size-6' : 'size-[18px]'} />}
  </span>
)

/** The first run fills the window; adding another account is a dialog. */
export function AddAccount({ page }: { page?: boolean }) {
  const [provider, setProvider] = useState<Provider | null>(null)
  const close = () => set({ panel: null })

  const grid = (
    <div className={cx('grid w-full grid-cols-[repeat(auto-fill,minmax(180px,1fr))] gap-2.5', !page && 'pb-2')}>
      {PROVIDERS.map((p) => (
        <button key={p.label} type="button" aria-label={p.label} onClick={() => setProvider(p)} style={{ '--mark': p.color } as CSSProperties}
          className="flex items-center gap-3 rounded-2xl border border-border bg-panel p-3 text-left shadow-[0_1px_2px_rgb(0_0_0/0.05)] transition-[border-color,box-shadow,transform] duration-150 hover:-translate-y-0.5 hover:border-[var(--mark)] hover:shadow-[var(--shadow-pop)]">
          <Mark p={p} />
          <span className="min-w-0">
            <span className="block truncate text-[13.5px] font-semibold">{p.label}</span>
            <span className="block truncate text-[11.5px] text-text-3">{p.how}</span>
          </span>
        </button>
      ))}
    </div>
  )

  if (!page) {
    return (
      <Modal open width={630} onOpenChange={(o) => !o && close()} title={provider ? `Add ${provider.label === 'Other' ? 'account' : provider.label}` : 'Add an account'} description={provider ? undefined : 'Your mail is kept on this computer, encrypted. Choose where it comes from.'}>
        {provider ? <Connect key={provider.label} provider={provider} back={() => setProvider(null)} /> : grid}
      </Modal>
    )
  }

  return (
    <section aria-label="Set up Simple Mail" className="min-w-0 flex-1 overflow-y-auto" style={{ background: 'radial-gradient(90% 55% at 50% 0%, var(--accent-soft), transparent 70%)' }}>
      <div className="mx-auto flex min-h-full max-w-[880px] flex-col justify-center px-8 py-8">
        {provider ? (
          <Connect key={provider.label} provider={provider} back={() => setProvider(null)} page />
        ) : (
          <div className="pop-in flex flex-col items-center text-center">
            <img src={icon} alt="" className="size-[76px] drop-shadow-lg" />
            <h1 className="mt-4 text-[30px] font-semibold tracking-[-0.025em]">Welcome to Simple Mail</h1>
            <p className="mt-1.5 max-w-[500px] text-[14.5px] leading-relaxed text-text-2">Fast, private email and calendar that lives on your computer. Where does your mail come from?</p>
            <div className="mt-7 w-full">{grid}</div>
            <ul className="mt-8 grid w-full grid-cols-[repeat(auto-fit,minmax(170px,1fr))] gap-3 border-t border-border pt-6 text-left">
              {FEATURES.map(([Icon, title, text]) => (
                <li key={title} className="flex gap-2.5">
                  <span className="flex size-8 shrink-0 items-center justify-center rounded-lg bg-accent-soft text-accent-ink"><Icon className="size-4" /></span>
                  <span><span className="block text-[12.5px] font-semibold">{title}</span><span className="block text-[11.5px] leading-snug text-text-3">{text}</span></span>
                </li>
              ))}
            </ul>
            <Btn variant="ghost" size="sm" className="mt-5" onClick={close}>Skip for now</Btn>
          </div>
        )}
      </div>
    </section>
  )
}

function Connect({ provider, back, page }: { provider: Provider; back: () => void; page?: boolean }) {
  const settings = useApp((s) => s.settings)
  const [email, setEmail] = useState('')
  const [name, setName] = useState('')
  const [password, setPassword] = useState('')
  const [shown, setShown] = useState(false)
  const [servers, setServers] = useState<Account | null>(null)
  const [client, setClient] = useState(settings?.microsoft_client ?? '')
  const [busy, setBusy] = useState('')
  const [problem, setProblem] = useState('')
  const microsoft = provider.id === 'outlook' || provider.id === 'microsoft365'
  const needsClient = microsoft && !settings?.microsoft_client
  const manual = provider.id === ''
  const note = provider.id === 'google' ? appPasswordNote(password) : null
  const steps = microsoft ? (needsClient ? REGISTER : SIGN_IN) : provider.steps
  const ready = email.includes('@') && (microsoft || !!password) && (!needsClient || !!client.trim())

  const submit = async () => {
    if (!ready || busy) return
    setProblem('')
    try {
      let account = servers
      if (!account) {
        setBusy('Finding the server settings…')
        account = await api.discover(email.trim(), provider.id)
        // For a server we had to look up, the person sees what was found before signing in.
        if (manual) {
          setServers(account)
          return
        }
      }
      account = { ...account, email: email.trim(), name: name.trim() }
      if (microsoft) {
        if (needsClient) {
          const next = { ...get().settings!, microsoft_client: client.trim() }
          await api.setSettings(next)
          set({ settings: next })
        }
        setBusy('Waiting for you to sign in in the browser…')
        await api.addOauthAccount(account)
      } else {
        setBusy('Signing in…')
        await api.addAccount(account, password)
      }
      await reloadAccounts()
      void reloadCalendars()
      set({ panel: null })
    } catch (e) {
      setProblem(errorMessage(e))
    } finally {
      setBusy('')
    }
  }

  const server = (key: 'imap' | 'smtp', label: string) =>
    servers && (
      <div className="grid grid-cols-[1fr_80px_110px] gap-2">
        <Field label={label}><input value={servers[key].host} onChange={(e) => setServers({ ...servers, [key]: { ...servers[key], host: e.target.value } })} className={inputCls} /></Field>
        <Field label="Port"><input type="number" value={servers[key].port || ''} onChange={(e) => setServers({ ...servers, [key]: { ...servers[key], port: Number(e.target.value) } })} className={inputCls} /></Field>
        <Field label="Security">
          <select value={servers[key].security} onChange={(e) => setServers({ ...servers, [key]: { ...servers[key], security: e.target.value as 'tls' } })} className={inputCls}>
            <option value="tls">TLS</option>
            <option value="starttls">STARTTLS</option>
            <option value="plain">None (this PC only)</option>
          </select>
        </Field>
      </div>
    )

  return (
    <div className={cx('pop-in', page ? 'grid items-start gap-8 min-[760px]:grid-cols-[1fr_390px]' : 'space-y-4 pb-2')}>
      <div>
        <button type="button" onClick={back} className="mb-4 inline-flex items-center gap-1.5 rounded-md text-[12.5px] font-medium text-text-2 hover:text-text">
          <ArrowLeft className="size-3.5" /> All providers
        </button>
        {page && (
          <div className="mb-5 flex items-center gap-3">
            <Mark p={provider} large />
            <h1 className="text-[24px] font-semibold tracking-[-0.02em]">Connect {manual ? 'your mail' : provider.label}</h1>
          </div>
        )}
        <ol className="space-y-3">
          {steps.map((s, i) => (
            <li key={s.text} className="flex gap-3">
              <span className="flex size-6 shrink-0 items-center justify-center rounded-full bg-accent-soft text-[12px] font-semibold text-accent-ink">{i + 1}</span>
              <span className="pt-0.5 leading-relaxed">
                <span className="select-text">{s.text}</span>
                {s.link && (
                  <button type="button" onClick={() => void attempt(() => api.openUrl(s.link![1]))} className="mt-1 flex items-center gap-1.5 text-[12.5px] font-medium text-accent-ink hover:underline">
                    {s.link[0]} <ExternalLink className="size-3" />
                  </button>
                )}
              </span>
            </li>
          ))}
        </ol>
        {provider.id === 'google' && (
          <p className="mt-4 rounded-lg bg-hover px-3 py-2 text-[12px] leading-relaxed text-text-2">
            If Google says the app password setting isn’t available, 2-Step Verification is still off, or your organisation or Advanced Protection doesn’t allow app passwords.
          </p>
        )}
      </div>

      <form className={cx('space-y-3.5', page && 'rounded-2xl border border-border bg-panel p-5 shadow-[var(--shadow-pop)]')} onSubmit={(e) => (e.preventDefault(), void submit())}>
        <Field label="Email address"><input autoFocus type="email" value={email} onChange={(e) => (setEmail(e.target.value), setServers(null))} className={inputCls} /></Field>
        <Field label="Your name" hint="Shown to the people you write to"><input value={name} onChange={(e) => setName(e.target.value)} className={inputCls} /></Field>
        {!microsoft && (
          <div>
            <div className="relative">
              <Field label={provider.password}>
                <input type={shown ? 'text' : 'password'} value={password} autoComplete="off" spellCheck={false} onChange={(e) => (setPassword(e.target.value), setProblem(''))} className={`${inputCls} pr-9`} />
              </Field>
              <IconBtn label={shown ? 'Hide password' : 'Show password'} tip={false} size="sm" className="absolute bottom-1 right-1" onClick={() => setShown(!shown)}>
                {shown ? <EyeOff className="size-3.5" /> : <Eye className="size-3.5" />}
              </IconBtn>
            </div>
            {note && (
              <p className={cx('mt-1 flex items-center gap-1 text-[11.5px]', note.state === 'ok' ? 'text-success' : note.state === 'wrong' ? 'text-danger' : 'text-text-3')}>
                {note.state === 'ok' && <Check className="size-3" />}
                {note.text}
              </p>
            )}
          </div>
        )}
        {needsClient && (
          <Field label="Application (client) ID"><input placeholder="00000000-0000-0000-0000-000000000000" value={client} onChange={(e) => setClient(e.target.value)} className={inputCls} /></Field>
        )}
        {server('imap', 'Incoming server (IMAP)')}
        {server('smtp', 'Outgoing server (SMTP)')}
        {servers && <Field label="User name"><input value={servers.username} onChange={(e) => setServers({ ...servers, username: e.target.value })} className={inputCls} /></Field>}
        {problem && (
          <div role="alert" className="flex gap-2.5 rounded-xl border border-danger/35 bg-danger/8 p-3 text-[12.5px] leading-relaxed">
            <TriangleAlert className="mt-0.5 size-4 shrink-0 text-danger" />
            <div className="min-w-0 select-text break-words">
              <p className="font-medium text-danger">{problem}</p>
              {provider.id === 'google' && <p className="mt-1 text-text-2">Check the address, and use an app password made while signed in to that same Google account.</p>}
            </div>
          </div>
        )}
        <Btn type="submit" variant="primary" size="lg" className="w-full" disabled={!!busy || !ready}>
          {microsoft ? 'Sign in with Microsoft' : manual && !servers ? 'Continue' : 'Add account'}
        </Btn>
        {busy && <p role="status" className="text-center text-[12px] text-text-2">{busy}</p>}
      </form>
    </div>
  )
}
