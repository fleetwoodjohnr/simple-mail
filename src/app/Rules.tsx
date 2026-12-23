import { useEffect, useState } from 'react'
import { Lightbulb, Plus, Trash2, X } from 'lucide-react'
import { api, type Condition, type Do, type Head, type Rule, type Suggestion, type Test } from '../lib/ipc'
import { when } from '../lib/format'
import { folderLabel } from '../lib/mail'
import { Btn, IconBtn, Modal, Switch, inputCls } from '../ui'
import { attempt, reloadAll, undo } from './actions'
import { set, toast, useApp } from './store'

const FIELDS = [['from', 'From'], ['to', 'To or Cc'], ['subject', 'Subject'], ['body', 'Message text'], ['list', 'Mailing list'], ['attachment', 'Attachment name'], ['size', 'Size (kB)'], ['age', 'Age (days)']] as const
const TEXT_TESTS: [Test, string][] = [['contains', 'contains'], ['lacks', 'does not contain'], ['is', 'is exactly'], ['ends', 'ends with']]
const NUMBER_TESTS: [Test, string][] = [['over', 'is over'], ['under', 'is under']]
const numeric = (field: string) => field === 'size' || field === 'age'
const ACTIONS = [['archive', 'Archive'], ['move', 'Move to folder'], ['label', 'Copy to folder'], ['tag', 'Add tag'], ['trash', 'Move to Trash'], ['read', 'Mark as read'], ['star', 'Star'], ['silence', 'Don’t notify']] as const

const fresh = (): Rule => ({ id: 0, name: '', enabled: true, account_id: null, all: true, conditions: [{ field: 'from', test: 'contains', value: '' }], actions: [{ kind: 'archive' }] })

const describe = (r: Rule) =>
  `If ${r.conditions.map((c) => `${FIELDS.find((f) => f[0] === c.field)?.[1].toLowerCase()} ${[...TEXT_TESTS, ...NUMBER_TESTS].find((t) => t[0] === c.test)?.[1]} “${c.value}”`).join(r.all ? ' and ' : ' or ')}: ${r.actions
    .map((a) => `${ACTIONS.find((x) => x[0] === a.kind)?.[1].toLowerCase()}${'folder' in a ? ` ${a.folder}` : 'tag' in a ? ` ${a.tag}` : ''}`)
    .join(', ')}`

const select = 'h-8 rounded-lg border border-border bg-panel px-2'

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

  // The folder a typed name refers to, if one of the rule's accounts has it.
  const found = (typed: string) => {
    const wanted = folderLabel(typed).toLowerCase()
    return folders.find((f) => !f.role && (rule.account_id === null || f.account_id === rule.account_id) && (f.label.toLowerCase() === wanted || f.name === typed))
  }
  const tidied = (): Rule => ({ ...rule, actions: rule.actions.map((a) => ('folder' in a ? { ...a, folder: found(a.folder)?.label ?? folderLabel(a.folder) } : a)) })
  const named = (): Rule => {
    const r = tidied()
    return { ...r, name: r.name.trim() || describe(r).slice(0, 60) }
  }
  const save = () =>
    void attempt(async () => {
      // A folder the rule names but no account has yet is made first.
      const missing = new Set(rule.actions.flatMap((a) => ('folder' in a && !found(a.folder) ? [folderLabel(a.folder)] : [])))
      for (const account of accounts.filter((a) => rule.account_id === null || a.id === rule.account_id))
        for (const folder of missing) await api.createFolder(account.id, folder)
      // So that a new tag is in the sidebar even before any mail has it.
      for (const a of rule.actions) if ('tag' in a) await api.createTag(a.tag)
      const n = await api.saveRule(named(), existing)
      await reloadAll()
      toast(n ? `Rule saved and applied to ${n === 1 ? '1 message' : `${n} messages`}` : 'Rule saved', n ? { label: 'Undo', run: undo } : undefined)
      onDone()
    })

  return (
    <div className="space-y-3">
      <input aria-label="Rule name" placeholder="Rule name (optional)" value={rule.name} onChange={(e) => change({ name: e.target.value })} className={inputCls} />
      <div className="flex flex-wrap items-center gap-2">
        <span>For mail in</span>
        <select aria-label="Account" value={rule.account_id ?? ''} onChange={(e) => change({ account_id: e.target.value ? Number(e.target.value) : null })} className={select}>
          <option value="">every account</option>
          {accounts.map((a) => <option key={a.id} value={a.id}>{a.email}</option>)}
        </select>
        <span>when</span>
        <select aria-label="Match" value={rule.all ? 'all' : 'any'} onChange={(e) => change({ all: e.target.value === 'all' })} className={select}>
          <option value="all">all of these hold</option>
          <option value="any">any of these holds</option>
        </select>
      </div>
      {rule.conditions.map((c, i) => (
        <div key={i} className="flex gap-2">
          <select
            aria-label="Field"
            value={c.field}
            onChange={(e) => {
              const field = e.target.value as Condition['field']
              condition(i, { field, test: numeric(field) ? 'over' : numeric(c.field) ? 'contains' : c.test })
            }}
            className={select}
          >
            {FIELDS.map(([v, l]) => <option key={v} value={v}>{l}</option>)}
          </select>
          <select aria-label="Test" value={c.test} onChange={(e) => condition(i, { test: e.target.value as Test })} className={select}>
            {(numeric(c.field) ? NUMBER_TESTS : TEXT_TESTS).map(([v, l]) => <option key={v} value={v}>{l}</option>)}
          </select>
          <input aria-label="Value" type={numeric(c.field) ? 'number' : 'text'} value={c.value} onChange={(e) => condition(i, { value: e.target.value })} className={inputCls} />
          <IconBtn label="Remove condition" tip={false} disabled={rule.conditions.length === 1} onClick={() => change({ conditions: rule.conditions.filter((_, j) => j !== i) })}><X className="size-3.5" /></IconBtn>
        </div>
      ))}
      <Btn size="sm" variant="ghost" onClick={() => change({ conditions: [...rule.conditions, { field: 'subject', test: 'contains', value: '' }] })}><Plus className="size-3.5" /> Condition</Btn>
      <div className="font-medium">Then</div>
      {rule.actions.map((a, i) => (
        <div key={i}>
        <div className="flex gap-2">
          <select
            aria-label="Action"
            value={a.kind}
            onChange={(e) => {
              const kind = e.target.value as Do['kind']
              action(i, kind === 'move' || kind === 'label' ? { kind, folder: '' } : kind === 'tag' ? { kind, tag: '' } : { kind })
            }}
            className={select}
          >
            {ACTIONS.map(([v, l]) => <option key={v} value={v}>{l}</option>)}
          </select>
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
        <div className="rounded-lg border border-border bg-panel-2 p-2">
          <p className="font-medium">{preview[0] ? `Matches ${preview[0]} messages in your inbox` : 'Matches nothing in your inbox right now'}</p>
          {preview[1].map((h) => (
            <p key={h.id} className="truncate text-[12px] text-text-2">{when(h.date)} · {h.from_name || h.from_addr} · {h.subject}</p>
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

export function Rules() {
  const editing = useApp((s) => s.editing)
  const [rules, setRules] = useState<Rule[]>([])
  const [ideas, setIdeas] = useState<Suggestion[]>([])
  const load = () =>
    void attempt(async () => {
      setRules(await api.rules())
      setIdeas(await api.suggestions())
    })
  useEffect(load, [])
  const done = () => (set({ editing: null }), load())
  const close = () => set({ panel: null, editing: null })

  return (
    <Modal open width={660} onOpenChange={(o) => !o && close()} title={editing ? (editing.id ? 'Edit rule' : 'New rule') : 'Rules'} description={editing ? undefined : 'Rules sort new mail as it arrives. They never send anything.'}>
      {editing ? (
        <Editor key={JSON.stringify(editing)} initial={editing} onDone={done} />
      ) : (
        <div className="space-y-4">
          {ideas.length > 0 && (
            <div className="space-y-2">
              <h3 className="flex items-center gap-1.5 font-semibold"><Lightbulb className="size-4 text-warn" /> Suggested from what you do</h3>
              {ideas.map((idea) => (
                <div key={idea.key} className="rounded-xl border border-border bg-panel-2 p-3">
                  <p className="font-medium">{idea.rule.name}</p>
                  <p className="text-[12px] text-text-2">{idea.detail}</p>
                  <div className="mt-2 flex gap-2">
                    <Btn size="sm" variant="primary" onClick={() => void attempt(async () => (await api.saveRule(idea.rule, true), toast('Rule added', { label: 'Undo', run: undo }), load()))}>Accept</Btn>
                    <Btn size="sm" onClick={() => set({ editing: idea.rule })}>Edit</Btn>
                    <Btn size="sm" variant="ghost" onClick={() => void attempt(async () => (await api.dismissSuggestion(idea.key), load()))}>Dismiss</Btn>
                  </div>
                </div>
              ))}
            </div>
          )}
          <div>
            {rules.map((r) => (
              <div key={r.id} className="flex items-center gap-3 border-b border-border py-2">
                <Switch label={`Enable ${r.name}`} checked={r.enabled} onChange={(enabled) => void attempt(async () => (await api.saveRule({ ...r, enabled }, false), load()))} />
                <button className="min-w-0 flex-1 text-left" onClick={() => set({ editing: r })}>
                  <div className="truncate font-medium">{r.name}</div>
                  <div className="truncate text-[12px] text-text-3">{describe(r)}</div>
                </button>
                <IconBtn label="Delete rule" onClick={() => void attempt(async () => (await api.deleteRule(r.id), load()))}><Trash2 className="size-4" /></IconBtn>
              </div>
            ))}
            {!rules.length && <p className="py-2 text-text-3">No rules yet. Suggestions appear here once Simple Mail has seen how you handle your mail.</p>}
          </div>
          <Btn variant="primary" onClick={() => set({ editing: fresh() })}><Plus className="size-3.5" /> New rule</Btn>
        </div>
      )}
    </Modal>
  )
}
