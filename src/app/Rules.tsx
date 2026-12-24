import { useEffect, useMemo, useState } from 'react'
import { Play, Plus, Trash2, X } from 'lucide-react'
import { api, type Analysis, type Condition, type Do, type Head, type Ran, type Rule, type Test } from '../lib/ipc'
import { when } from '../lib/format'
import { accountLabel, folderLabel } from '../lib/mail'
import { Btn, IconBtn, Modal, Segmented, Select, Switch, inputCls } from '../ui'
import { attempt, installRules, messages, reloadAll, ruleFolder, undo } from './actions'
import { set, toast, useApp } from './store'

const FIELDS = [['from', 'From'], ['to', 'To or Cc'], ['subject', 'Subject'], ['body', 'Message text'], ['list', 'Mailing list'], ['attachment', 'Attachment name'], ['size', 'Size (kB)'], ['age', 'Age (days)']] as const
const TEXT_TESTS: [Test, string][] = [['contains', 'contains'], ['lacks', 'does not contain'], ['is', 'is exactly'], ['ends', 'ends with']]
const NUMBER_TESTS: [Test, string][] = [['over', 'is over'], ['under', 'is under']]
const numeric = (field: string) => field === 'size' || field === 'age'
const ACTIONS = [['archive', 'Archive'], ['move', 'Move to folder'], ['label', 'Copy to folder'], ['tag', 'Add tag'], ['trash', 'Move to Trash'], ['read', 'Mark as read'], ['star', 'Star'], ['silence', 'Don’t notify']] as const

const fresh = (): Rule => ({ id: 0, name: '', enabled: true, account_id: null, all: true, conditions: [{ field: 'from', test: 'contains', value: '' }], actions: [{ kind: 'archive' }] })

const describe = (r: Rule) =>
  `If ${r.conditions.map((c) => !c.value.trim() && (c.field === 'list' || c.field === 'attachment') ? (c.field === 'list' ? 'sent to any mailing list' : 'it has any attachment') : `${FIELDS.find((f) => f[0] === c.field)?.[1].toLowerCase()} ${[...TEXT_TESTS, ...NUMBER_TESTS].find((t) => t[0] === c.test)?.[1]} “${c.value}”`).join(r.all ? ' and ' : ' or ')}: ${r.actions
    .map((a) => `${ACTIONS.find((x) => x[0] === a.kind)?.[1].toLowerCase()}${'folder' in a ? ` ${a.folder}` : 'tag' in a ? ` ${a.tag}` : ''}`)
    .join(', ')}`

/** A new rule about one sender. */
export const senderRule = (addr: string): Rule => ({ ...fresh(), name: `Mail from ${addr}`, conditions: [{ field: 'from', test: 'is', value: addr }] })

/** Which account a page or run is about. Not shown when there is only one. */
export function AccountPick({ value, onChange }: { value: number | null; onChange: (id: number | null) => void }) {
  const accounts = useApp((s) => s.accounts)
  if (accounts.length < 2) return null
  return (
    <Select aria-label="Inbox" value={value ?? ''} onChange={(e) => onChange(e.target.value ? Number(e.target.value) : null)}>
      <option value="">All inboxes</option>
      {accounts.map((a) => <option key={a.id} value={a.id}>{accountLabel(a, accounts)}</option>)}
    </Select>
  )
}

function Editor({ initial, onDone }: { initial: Rule; onDone: () => void }) {
  const accounts = useApp((s) => s.accounts)
  const folders = useApp((s) => s.folders)
  const tags = useApp((s) => s.tags)
  const [rule, setRule] = useState(initial)
  const [existing, setExisting] = useState(true)
  const [preview, setPreview] = useState<[number, Head[]] | null>(null)
  const change = (part: Partial<Rule>) => (setRule({ ...rule, ...part }), setPreview(null))
  const condition = (i: number, part: Partial<Condition>) => change({ conditions: rule.conditions.map((c, j) => (j === i ? { ...c, ...part } : c)) })
  const action = (i: number, next: Do) => change({ actions: rule.actions.map((a, j) => (j === i ? next : a)) })
  const names = [...new Set(folders.filter((f) => !f.role && (rule.account_id === null || f.account_id === rule.account_id)).map((f) => f.label))]
  const complete = rule.conditions.length > 0 && rule.actions.length > 0 && rule.conditions.every((c) => c.value.trim() || c.field === 'list' || c.field === 'attachment') && rule.actions.every((a) => (!('folder' in a) || a.folder.trim()) && (!('tag' in a) || a.tag.trim()))

  const found = (typed: string) => ruleFolder(rule, typed)
  const named = (): Rule => ({ ...rule, name: rule.name.trim() || describe(rule).slice(0, 60) })
  const save = () =>
    void attempt(async () => {
      await installRules([named()], existing)
      onDone()
    })

  return (
    <div className="space-y-3">
      <input aria-label="Rule name" placeholder="Rule name (optional)" value={rule.name} onChange={(e) => change({ name: e.target.value })} className={inputCls} />
      <div className="flex flex-wrap items-center gap-2">
        <span>For mail in</span>
        <Select aria-label="Account" value={rule.account_id ?? ''} onChange={(e) => change({ account_id: e.target.value ? Number(e.target.value) : null })}>
          <option value="">every account</option>
          {accounts.map((a) => <option key={a.id} value={a.id}>{a.email}</option>)}
        </Select>
        <span>when</span>
        <Select aria-label="Match" value={rule.all ? 'all' : 'any'} onChange={(e) => change({ all: e.target.value === 'all' })}>
          <option value="all">all of these hold</option>
          <option value="any">any of these holds</option>
        </Select>
      </div>
      {rule.conditions.map((c, i) => (
        <div key={i} className="flex gap-2">
          <Select
            aria-label="Field"
            value={c.field}
            onChange={(e) => {
              const field = e.target.value as Condition['field']
              condition(i, { field, test: numeric(field) ? 'over' : numeric(c.field) ? 'contains' : c.test })
            }}
          >
            {FIELDS.map(([v, l]) => <option key={v} value={v}>{l}</option>)}
          </Select>
          <Select aria-label="Test" value={c.test} onChange={(e) => condition(i, { test: e.target.value as Test })}>
            {(numeric(c.field) ? NUMBER_TESTS : TEXT_TESTS).map(([v, l]) => <option key={v} value={v}>{l}</option>)}
          </Select>
          <input aria-label="Value" type={numeric(c.field) ? 'number' : 'text'} value={c.value} onChange={(e) => condition(i, { value: e.target.value })} className={inputCls} />
          <IconBtn label="Remove condition" tip={false} disabled={rule.conditions.length === 1} onClick={() => change({ conditions: rule.conditions.filter((_, j) => j !== i) })}><X className="size-3.5" /></IconBtn>
        </div>
      ))}
      <Btn size="sm" variant="ghost" onClick={() => change({ conditions: [...rule.conditions, { field: 'subject', test: 'contains', value: '' }] })}><Plus className="size-3.5" /> Condition</Btn>
      <div className="font-medium">Then</div>
      {rule.actions.map((a, i) => (
        <div key={i}>
        <div className="flex gap-2">
          <Select
            aria-label="Action"
            value={a.kind}
            onChange={(e) => {
              const kind = e.target.value as Do['kind']
              action(i, kind === 'move' || kind === 'label' ? { kind, folder: '' } : kind === 'tag' ? { kind, tag: '' } : { kind })
            }}
          >
            {ACTIONS.map(([v, l]) => <option key={v} value={v}>{l}</option>)}
          </Select>
          {'tag' in a && (
            <>
              <input aria-label="Tag" list="rule-tags" placeholder="Tag name" value={a.tag} onChange={(e) => action(i, { kind: 'tag', tag: e.target.value })} className={inputCls} />
              <datalist id="rule-tags">{tags.map((t) => <option key={t.name} value={t.name} />)}</datalist>
            </>
          )}
          {'folder' in a && (
            <>
              <input aria-label="Folder" list="rule-folders" placeholder="Folder name" value={a.folder} onChange={(e) => action(i, { kind: a.kind, folder: e.target.value })} className={inputCls} />
              <datalist id="rule-folders">{names.map((n) => <option key={n} value={n} />)}</datalist>
            </>
          )}
          <IconBtn label="Remove action" tip={false} disabled={rule.actions.length === 1} onClick={() => change({ actions: rule.actions.filter((_, j) => j !== i) })}><X className="size-3.5" /></IconBtn>
        </div>
        {'folder' in a && folderLabel(a.folder) && !found(a.folder) && <p className="mt-1 text-[11.5px] text-text-3">“{folderLabel(a.folder)}” is a new folder. It is created when you save.</p>}
        </div>
      ))}
      <Btn size="sm" variant="ghost" onClick={() => change({ actions: [...rule.actions, { kind: 'read' }] })}><Plus className="size-3.5" /> Action</Btn>
      <label className="flex items-center gap-2"><input type="checkbox" checked={existing} onChange={(e) => setExisting(e.target.checked)} /> Also apply to mail already in the inbox</label>
      {preview && (
        <div className="rounded-xl bg-panel-2 p-3">
          <p className="font-medium">{preview[0] ? `Matches ${preview[0]} messages in your inbox` : 'Matches nothing in your inbox right now'}</p>
          {preview[1].map((h) => (
            <p key={h.id} className="truncate text-[12px] text-text-2">{when(h.date)}, {h.from_name || h.from_addr}: {h.subject}</p>
          ))}
        </div>
      )}
      <div className="flex justify-end gap-2">
        <Btn className="mr-auto" disabled={!complete} onClick={() => void attempt(async () => setPreview(await api.previewRule(named())))}>Preview</Btn>
        <Btn onClick={onDone}>Cancel</Btn>
        <Btn variant="primary" disabled={!complete} onClick={save}>Save rule</Btn>
      </div>
    </div>
  )
}

/** The rule window. It opens over whatever is on screen. */
export function RuleEditor() {
  const editing = useApp((s) => s.editing)
  const close = () => set({ editing: null })
  if (!editing) return null
  return (
    <Modal open width={660} onOpenChange={(o) => !o && close()} title={editing.id ? 'Edit rule' : 'New rule'}>
      <Editor key={JSON.stringify(editing)} initial={editing} onDone={close} />
    </Modal>
  )
}

/** Picks an inbox and rules, says what would happen, then does it with one Undo. */
export function RunRules() {
  const picked = useApp((s) => s.running)
  const [rules, setRules] = useState<Rule[]>()
  const [on, setOn] = useState<number[]>(picked)
  const [account, setAccount] = useState<number | null>(null)
  const [counts, setCounts] = useState<Map<number, number>>()
  const [ran, setRan] = useState<Ran>()
  const [busy, setBusy] = useState(false)
  const close = () => set({ panel: null, running: [] })
  useEffect(() => {
    void attempt(async () => {
      const all = await api.rules()
      setRules(all)
      if (!picked.length) setOn(all.filter((r) => r.enabled).map((r) => r.id))
    })
  }, [picked])
  useEffect(() => {
    if (!rules) return
    let current = true
    setCounts(undefined)
    void attempt(() => api.runRules(rules.map((r) => r.id), account, true)).then((r) => current && r && setCounts(new Map(r.rules)))
    return () => void (current = false)
  }, [rules, account])
  // A message that several rules match is counted once in the total.
  useEffect(() => {
    if (!rules) return
    let current = true
    setRan(undefined)
    void attempt(() => api.runRules(on, account, true)).then((r) => current && r && setRan(r))
    return () => void (current = false)
  }, [rules, on, account])
  const run = async () => {
    setBusy(true)
    const done = await attempt(() => api.runRules(on, account, false))
    setBusy(false)
    if (!done) return
    close()
    toast(done.total ? `Rules applied to ${messages(done.total)}` : 'No messages matched', done.total ? { label: 'Undo', run: undo } : undefined)
    await attempt(reloadAll)
  }
  const binned = rules?.some((r) => on.includes(r.id) && toTrash(r) && counts?.get(r.id))
  return (
    <Modal
      open
      width={560}
      onOpenChange={(o) => !o && close()}
      title="Run rules now"
      description="Applies rules to mail that is already in the inbox. You can undo the whole run."
      footer={
        <>
          <p role="status" className="mr-auto text-text-2">{!on.length ? 'Choose at least one rule' : !ran ? 'Counting…' : ran.total ? `Will change ${messages(ran.total)}${binned ? ', some moved to Trash' : ''}` : 'Nothing matches right now'}</p>
          <Btn onClick={close}>Cancel</Btn>
          <Btn variant="primary" disabled={busy || !ran?.total || !on.length} onClick={() => void run()}><Play className="size-3.5" /> Run</Btn>
        </>
      }
    >
      <div className="space-y-2 pb-2">
        <AccountPick value={account} onChange={setAccount} />
        <ul>
          {rules?.map((r) => (
            <li key={r.id}>
              <label className="flex items-center gap-3 rounded-[10px] px-2 py-2 hover:bg-hover">
                <input type="checkbox" checked={on.includes(r.id)} onChange={(e) => setOn(e.target.checked ? [...on, r.id] : on.filter((id) => id !== r.id))} />
                <span className="min-w-0 flex-1">
                  <span className="block truncate font-medium">{r.name}{!r.enabled && <span className="font-normal text-text-3"> (off for new mail)</span>}</span>
                  <span className="block truncate text-[12px] text-text-3">{describe(r)}</span>
                </span>
                <span className="shrink-0 tabular-nums text-text-2">{counts ? messages(counts.get(r.id) ?? 0) : '…'}</span>
              </label>
            </li>
          ))}
        </ul>
        {rules && !rules.length && <p className="py-4 text-text-3">There are no rules yet. Make one, or accept a suggestion.</p>}
      </div>
    </Modal>
  )
}

const toTrash = (r: Rule) => r.actions.some((a) => a.kind === 'trash')

/** A share of the inbox as a bar, with its number beside it. */
function Share({ label, n, of }: { label: string; n: number; of: number }) {
  const share = of ? Math.round((n / of) * 100) : 0
  return (
    <div className="grid grid-cols-[88px_1fr_96px] items-center gap-3" title={`${label}: ${n.toLocaleString()} of ${of.toLocaleString()} messages`}>
      <span className="text-text-2">{label}</span>
      <span className="h-2 rounded-r bg-hover"><span className="block h-full rounded-r bg-accent" style={{ width: `${share}%` }} /></span>
      <span className="text-right tabular-nums">{n.toLocaleString()} <span className="text-text-3">({share}%)</span></span>
    </div>
  )
}

function Overview({ data }: { data: Analysis }) {
  const most = Math.max(1, ...data.senders.map((s) => s.count))
  return (
    <div className="grid gap-x-10 gap-y-6 lg:grid-cols-2">
      <section>
        <h2 className="text-[15px] font-semibold">What is in the inbox</h2>
        <p className="mb-3 mt-0.5 text-text-3">{messages(data.total)}, {data.unread.toLocaleString()} unread. {data.old.toLocaleString()} are older than 30 days{data.ruled ? ` and ${data.ruled.toLocaleString()} match a rule you already have` : ''}.</p>
        <div className="space-y-2.5">
          <Share label="People" n={data.people} of={data.total} />
          <Share label="Mailing lists" n={data.lists} of={data.total} />
          <Share label="Automated" n={data.automated} of={data.total} />
        </div>
      </section>
      {data.senders.length > 0 && (
      <section>
        <h2 className="text-[15px] font-semibold">Who fills it</h2>
        <p className="mb-2 mt-0.5 flex items-center gap-3 text-text-3">
          <span className="flex items-center gap-1.5"><span className="size-2 rounded-sm bg-accent" /> Opened</span>
          <span className="flex items-center gap-1.5"><span className="size-2 rounded-sm bg-accent/30" /> Not opened</span>
        </p>
        <ul>
          {data.senders.map((s) => (
            <li key={s.addr}>
              <button title={`${s.addr}: opened ${s.opened} of ${s.count}. Make a rule for this sender.`} onClick={() => set({ editing: senderRule(s.addr) })} className="-mx-2 grid w-[calc(100%+16px)] grid-cols-[minmax(0,1fr)_minmax(60px,0.8fr)_64px] items-center gap-3 rounded-lg px-2 py-1 text-left hover:bg-hover">
                <span className="truncate">{s.name || s.addr}</span>
                <span className="flex h-2 gap-px" style={{ width: `${(s.count / most) * 100}%` }}>
                  {s.opened > 0 && <span className="h-full rounded-r bg-accent" style={{ flex: s.opened }} />}
                  {s.count > s.opened && <span className="h-full rounded-r bg-accent/30" style={{ flex: s.count - s.opened }} />}
                </span>
                <span className="text-right tabular-nums text-text-2">{s.opened}/{s.count}</span>
              </button>
            </li>
          ))}
        </ul>
      </section>
      )}
    </div>
  )
}

function Suggestions({ data }: { data: Analysis }) {
  const [on, setOn] = useState<string[]>([])
  const [busy, setBusy] = useState(false)
  const chosen = data.suggestions.filter((s) => on.includes(s.key))
  const reach = (list: Analysis['suggestions']) => new Set(list.flatMap((s) => s.ids)).size
  const apply = async () => {
    setBusy(true)
    await attempt(() => installRules(chosen.map((s) => s.rule), true))
    setOn([])
    setBusy(false)
  }
  if (!data.suggestions.length) return <p className="rounded-xl bg-panel-2 p-5 text-text-2">No suggestions right now. They come from what fills your inbox and from how you file, open and delete mail.</p>
  return (
    <section>
      <div className="sticky top-0 z-10 flex items-center gap-2 bg-panel py-2">
        <div className="min-w-0 flex-1">
          <h2 className="text-[15px] font-semibold">Suggested rules</h2>
          <p role="status" className="text-text-3">{chosen.length ? `${chosen.length} chosen, for ${messages(reach(chosen))} in the inbox` : `Together these would sort ${reach(data.suggestions).toLocaleString()} of ${messages(data.total)}`}</p>
        </div>
        <Btn variant="ghost" onClick={() => setOn(chosen.length ? [] : data.suggestions.filter((s) => !toTrash(s.rule)).map((s) => s.key))}>{chosen.length ? 'Choose none' : 'Choose all except Trash'}</Btn>
        <Btn variant="primary" disabled={!chosen.length || busy} onClick={() => void apply()}>{busy ? 'Applying…' : 'Add and run'}</Btn>
      </div>
      <ul className="divide-y divide-border">
        {data.suggestions.map((idea) => (
          <li key={idea.key} className="flex gap-3 py-3.5">
            <input type="checkbox" aria-label={`Choose ${idea.rule.name}`} className="mt-1 size-4 shrink-0" checked={on.includes(idea.key)} onChange={(e) => setOn(e.target.checked ? [...on, idea.key] : on.filter((k) => k !== idea.key))} />
            <div className="min-w-0 flex-1">
              <p className="font-semibold [overflow-wrap:anywhere]">{idea.rule.name}{toTrash(idea.rule) && <span className="ml-2 rounded-md bg-danger/10 px-1.5 py-0.5 text-[11.5px] font-medium text-danger">Moves to Trash</span>}</p>
              <p className="mt-0.5 text-text-2">{idea.detail}</p>
              {idea.samples.length > 0 && <p className="mt-1 truncate text-[12px] text-text-3">Such as {idea.samples.map((s) => `“${s || '(no subject)'}”`).join(', ')}</p>}
              <p className="mt-1 text-[12px] text-text-3">{describe(idea.rule)}</p>
            </div>
            <div className="flex shrink-0 flex-col items-end gap-1.5">
              <span className="tabular-nums text-text-2">{idea.ids.length ? messages(idea.ids.length) : 'New mail only'}</span>
              <span className="flex gap-1">
                <Btn size="sm" onClick={() => set({ editing: idea.rule })}>Edit</Btn>
                <Btn size="sm" variant="ghost" onClick={() => void attempt(async () => (await api.dismissSuggestion(idea.key), await reloadAll()))}>Dismiss</Btn>
              </span>
            </div>
          </li>
        ))}
      </ul>
    </section>
  )
}

export function Rules() {
  const version = useApp((s) => s.mailVersion)
  const accounts = useApp((s) => s.accounts)
  const [tab, setTab] = useState<'suggestions' | 'rules'>('suggestions')
  const [account, setAccount] = useState<number | null>(null)
  const [rules, setRules] = useState<Rule[]>()
  const [data, setData] = useState<Analysis>()
  useEffect(() => {
    let current = true
    void attempt(async () => {
      const mine = await api.rules()
      if (current) setRules(mine)
      const found = await api.analyze(account)
      if (current) setData(found)
    })
    return () => void (current = false)
  }, [version, account])
  const names = useMemo(() => new Map(accounts.map((a) => [a.id, accountLabel(a, accounts)])), [accounts])
  const remove = (r: Rule) =>
    void attempt(async () => {
      await api.deleteRule(r.id)
      await reloadAll()
      toast(`Deleted the rule “${r.name}”`, { label: 'Undo', run: () => attempt(async () => (await api.saveRule({ ...r, id: 0 }), await reloadAll())) })
    })

  return (
    <section aria-label="Rules" className="sheet min-w-0 flex-1 overflow-y-auto">
      <div className="mx-auto max-w-[980px] px-8 pb-10 pt-7">
        <header className="flex flex-wrap items-center gap-2">
          <div className="min-w-0 flex-1">
            <h1 className="text-[26px] font-semibold tracking-[-0.025em]">Rules</h1>
            <p className="text-text-3">Rules sort new mail as it arrives. They never send anything.</p>
          </div>
          <Btn disabled={!rules?.length} onClick={() => set({ panel: 'run-rules', running: [] })}><Play className="size-3.5" /> Run rules now</Btn>
          <Btn variant="primary" onClick={() => set({ editing: fresh() })}><Plus className="size-3.5" /> New rule</Btn>
        </header>
        <div className="mb-6 mt-5 flex flex-wrap items-center gap-3">
          <Segmented label="Show" value={tab} onChange={setTab} options={[{ value: 'suggestions', label: 'Suggestions' }, { value: 'rules', label: `My rules${rules?.length ? ` (${rules.length})` : ''}` }]} />
          {tab === 'suggestions' && <AccountPick value={account} onChange={setAccount} />}
        </div>
        {tab === 'suggestions' ? (
          data ? <div className="space-y-8">{data.total > 0 && <Overview data={data} />}<Suggestions data={data} /></div> : <p role="status" className="text-text-3">Looking through your inbox…</p>
        ) : (
          <ul className="divide-y divide-border">
            {rules?.map((r) => (
              <li key={r.id} className="flex items-center gap-3 py-3">
                <Switch label={`Enable ${r.name}`} checked={r.enabled} onChange={(enabled) => void attempt(async () => (await api.saveRule({ ...r, enabled }), await reloadAll()))} />
                <button className="min-w-0 flex-1 text-left" onClick={() => set({ editing: r })}>
                  <span className="block truncate font-medium">{r.name}{r.account_id !== null && <span className="font-normal text-text-3"> in {names.get(r.account_id)}</span>}</span>
                  <span className="block truncate text-[12px] text-text-3">{describe(r)}</span>
                </button>
                <Btn size="sm" aria-label={`Run ${r.name}`} onClick={() => set({ panel: 'run-rules', running: [r.id] })}><Play className="size-3" /> Run</Btn>
                <IconBtn label={`Delete ${r.name}`} onClick={() => remove(r)}><Trash2 className="size-4" /></IconBtn>
              </li>
            ))}
            {rules && !rules.length && <li className="py-6 text-text-3">No rules yet. Make one, or look through the suggestions.</li>}
          </ul>
        )}
      </div>
    </section>
  )
}
