import { useState } from 'react'
import { api, errorMessage, type Account } from '../lib/ipc'
import { Btn, Field, Modal, inputCls } from '../ui'
import { attempt, reloadAccounts, reloadCalendars } from './actions'
import { get, set, useApp } from './store'

interface Provider { id: string; label: string; hint: string; help?: string; password: string }

const PROVIDERS: Provider[] = [
  { id: 'google', label: 'Gmail', password: 'App password', help: 'https://myaccount.google.com/apppasswords', hint: 'Google needs an app password (16 letters), not your normal password. Turn on 2-Step Verification first, then make one for “Simple Mail”.' },
  { id: 'outlook', label: 'Outlook.com', password: '', hint: 'Sign in with Microsoft in your browser. Simple Mail never sees your password.' },
  { id: 'microsoft365', label: 'Microsoft 365', password: '', hint: 'Work or school accounts. Your organisation may need to approve the app first.' },
  { id: 'icloud', label: 'iCloud', password: 'App-specific password', help: 'https://account.apple.com/account/manage', hint: 'Apple needs an app-specific password, made under Sign-In and Security.' },
  { id: 'yahoo', label: 'Yahoo', password: 'App password', help: 'https://login.yahoo.com/account/security', hint: 'Yahoo needs an app password, made under Account security.' },
  { id: 'aol', label: 'AOL', password: 'App password', help: 'https://login.aol.com/account/security', hint: 'AOL needs an app password, made under Account security.' },
  { id: 'fastmail', label: 'Fastmail', password: 'App password', help: 'https://app.fastmail.com/settings/security', hint: 'Make an app password under Privacy & Security.' },
  { id: 'zoho', label: 'Zoho', password: 'App password', help: 'https://accounts.zoho.com/home#security/app_password', hint: 'Turn on IMAP in Zoho Mail settings and make an app password.' },
  { id: 'gmx', label: 'GMX', password: 'Password', hint: 'Turn on POP3 and IMAP access in GMX settings first.' },
  { id: 'proton', label: 'Proton Mail', password: 'Bridge password', hint: 'Start Proton Mail Bridge and use the password it shows for this account (not your Proton password).' },
  { id: '', label: 'Other', password: 'Password', hint: 'Any provider with IMAP and SMTP. The server settings are found from your address.' },
]

export function AddAccount() {
  const first = useApp((s) => !s.accounts.length)
  const settings = useApp((s) => s.settings)
  const [provider, setProvider] = useState<Provider | null>(null)
  const [email, setEmail] = useState('')
  const [name, setName] = useState('')
  const [password, setPassword] = useState('')
  const [servers, setServers] = useState<Account | null>(null)
  const [client, setClient] = useState(settings?.microsoft_client ?? '')
  const [busy, setBusy] = useState('')
  const [problem, setProblem] = useState('')
  const microsoft = provider?.id === 'outlook' || provider?.id === 'microsoft365'
  const needsClient = microsoft && !settings?.microsoft_client
  const manual = provider?.id === ''

  const close = () => set({ panel: null })

  const submit = async () => {
    if (!provider) return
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
          const current = get().settings!
          const next = { ...current, microsoft_client: client.trim() }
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
      close()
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
    <Modal
      open
      width={520}
      onOpenChange={(o) => !o && close()}
      title={provider ? `Add ${provider.label || 'account'}` : first ? 'Welcome to Simple Mail' : 'Add an account'}
      description={provider ? provider.hint : 'Your mail is kept on this computer, encrypted. Choose where it comes from.'}
      footer={
        provider && (
          <>
            <Btn variant="ghost" className="mr-auto" onClick={() => (setProvider(null), setServers(null), setProblem(''))}>Back</Btn>
            {busy && <span role="status" className="text-[12px] text-text-2">{busy}</span>}
            <Btn variant="primary" disabled={!!busy || !email.includes('@') || (!microsoft && !password) || (needsClient && !client.trim())} onClick={() => void submit()}>
              {microsoft ? 'Sign in with Microsoft' : manual && !servers ? 'Continue' : 'Add account'}
            </Btn>
          </>
        )
      }
    >
      {!provider ? (
        <div className="grid grid-cols-3 gap-2 pb-2">
          {PROVIDERS.map((p) => (
            <Btn key={p.label} size="lg" onClick={() => setProvider(p)}>{p.label}</Btn>
          ))}
        </div>
      ) : (
        <form className="space-y-3" onSubmit={(e) => (e.preventDefault(), void submit())}>
          <Field label="Email address"><input autoFocus type="email" value={email} onChange={(e) => (setEmail(e.target.value), setServers(null))} className={inputCls} /></Field>
          <Field label="Your name" hint="Shown to the people you write to"><input value={name} onChange={(e) => setName(e.target.value)} className={inputCls} /></Field>
          {!microsoft && (
            <Field label={provider.password}>
              <input type="password" value={password} autoComplete="off" onChange={(e) => setPassword(e.target.value)} className={inputCls} />
              {provider.help && <button type="button" className="mt-1 text-[12px] text-accent-ink hover:underline" onClick={() => void attempt(() => api.openUrl(provider.help!))}>Make one in your browser</button>}
            </Field>
          )}
          {needsClient && (
            <div className="rounded-lg border border-border bg-panel-2 p-3 text-[12px] leading-relaxed text-text-2">
              <p className="font-semibold text-text">Microsoft needs an app registration, once</p>
              <ol className="list-decimal pl-4">
                <li>Open <button type="button" className="text-accent-ink hover:underline" onClick={() => void attempt(() => api.openUrl('https://entra.microsoft.com/#view/Microsoft_AAD_RegisteredApps/ApplicationsListBlade'))}>Microsoft Entra, App registrations</button> and choose New registration.</li>
                <li>Name it Simple Mail. Account types: any organisation and personal Microsoft accounts.</li>
                <li>Redirect URI: “Public client/native (mobile & desktop)”, <code className="select-text">http://localhost</code></li>
                <li>Register, then copy the Application (client) ID here.</li>
              </ol>
              <input aria-label="Application (client) ID" placeholder="00000000-0000-0000-0000-000000000000" value={client} onChange={(e) => setClient(e.target.value)} className={`${inputCls} mt-2`} />
            </div>
          )}
          {server('imap', 'Incoming server (IMAP)')}
          {server('smtp', 'Outgoing server (SMTP)')}
          {servers && <Field label="User name"><input value={servers.username} onChange={(e) => setServers({ ...servers, username: e.target.value })} className={inputCls} /></Field>}
          {problem && <p role="alert" className="text-danger select-text">{problem}</p>}
          <button type="submit" className="hidden" />
        </form>
      )}
    </Modal>
  )
}
