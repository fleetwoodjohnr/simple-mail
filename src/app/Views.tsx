// Choosing what a list shows, and keeping that as a view.
import { useState } from 'react'
import { GROUPS, PERIODS, accountLabel, type Filter, type Look, type View } from '../lib/mail'
import { Btn, Chip, Field, Modal, Select, inputCls } from '../ui'
import { saveView, openView } from './actions'
import { get, set, toast, useApp } from './store'

export const PLACES = [
  ['inbox', 'Inbox'], ['all', 'All mail'], ['starred', 'Starred'], ['snoozed', 'Snoozed'], ['sent', 'Sent'], ['archive', 'Archive'], ['spam', 'Spam'], ['trash', 'Trash'],
] as const

/** Every filter there is, for the list's own menu and for the view window. */
export function FilterFields({ filter, onChange }: { filter: Filter; onChange: (part: Partial<Filter>) => void }) {
  const tags = useApp((s) => s.tags)
  const pick = (key: keyof Filter, label: string, options: readonly (readonly [string, string])[]) => (
    <Field label={label}>
      <Select aria-label={label === 'Tag' ? 'Filter by tag' : label} className="w-full" value={filter[key] as string} onChange={(e) => onChange({ [key]: e.target.value })}>
        {options.map(([value, text]) => <option key={value} value={value}>{text}</option>)}
      </Select>
    </Field>
  )
  const toggle = (key: 'starred' | 'attach' | 'waiting', label: string) => <Chip on={filter[key]} onClick={() => onChange({ [key]: !filter[key] })}>{label}</Chip>
  // A tag that was deleted elsewhere is still what this filter asks for.
  const names = [...new Set([...tags.map((t) => t.name), ...(filter.tag ? [filter.tag] : [])])]
  const periods = Object.entries(PERIODS)
  return (
    <div className="space-y-3">
      <div className="flex flex-wrap gap-1.5">
        {toggle('waiting', 'Needs my reply')}
        {toggle('starred', 'Starred')}
        {toggle('attach', 'With attachments')}
      </div>
      <div className="grid grid-cols-2 gap-x-3 gap-y-2.5">
        {pick('read', 'Read or not', [['', 'Any'], ['unread', 'Unread'], ['read', 'Read']])}
        {pick('importance', 'Importance', [['', 'Any'], ['important', 'Important'], ['low', 'Can wait']])}
        {pick('kind', 'Kind of sender', [['', 'Anyone'], ['people', 'People'], ['list', 'Mailing lists']])}
        {pick('tag', 'Tag', [['', 'Any'], ...names.map((n) => [n, n] as const)])}
        {pick('newer', 'Received in the last', [['', 'Any time'], ...periods])}
        {pick('older', 'Older than', [['', 'Any age'], ...periods.slice(1)])}
        <Field label="From"><input value={filter.from} spellCheck={false} placeholder="Name or address" onChange={(e) => onChange({ from: e.target.value })} className={inputCls} /></Field>
        <Field label="Subject has"><input value={filter.subject} placeholder="Words" onChange={(e) => onChange({ subject: e.target.value })} className={inputCls} /></Field>
        {pick('larger', 'Larger than', [['', 'Any size'], ['1', '1 MB'], ['5', '5 MB'], ['10', '10 MB']])}
      </div>
    </div>
  )
}

/** Makes or changes a saved view. */
export function ViewDialog({ initial, isNew }: { initial: View; isNew: boolean }) {
  const accounts = useApp((s) => s.accounts)
  const folders = useApp((s) => s.folders)
  const [view, setView] = useState(initial)
  const change = (part: Partial<View>) => setView((v) => ({ ...v, ...part }))
  const folder = (value: string) => folders.find((f) => `folder:${f.id}` === value)
  const place = (value: string) => change({ view: value, ...(folder(value) ? { account: folder(value)!.account_id } : {}) } satisfies Partial<Look>)
  const close = () => set({ dialog: null })
  const save = async () => {
    const named = { ...view, name: view.name.trim() }
    close()
    await saveView(named)
    if (isNew || get().savedView === view.id) openView(named)
    toast(isNew ? `Saved the view “${named.name}”` : 'View saved')
  }
  return (
    <Modal open width={520} onOpenChange={(o) => !o && close()} title={isNew ? 'New view' : 'Edit view'} description="A view is a list with its filters, one click away in the sidebar."
      footer={
        <>
          <Btn onClick={close}>Cancel</Btn>
          <Btn type="submit" form="view" variant="primary" disabled={!view.name.trim()}>{isNew ? 'Save view' : 'Save changes'}</Btn>
        </>
      }
    >
      <form id="view" className="space-y-4 pb-2" onSubmit={(e) => (e.preventDefault(), view.name.trim() && void save())}>
        <Field label="View name"><input autoFocus value={view.name} maxLength={60} placeholder="Such as Work, or Bills to pay" onChange={(e) => change({ name: e.target.value })} className={inputCls} /></Field>
        <div className="grid grid-cols-2 gap-3">
          <Field label="Look in">
            <Select className="w-full" value={view.view} onChange={(e) => place(e.target.value)}>
              {PLACES.map(([value, label]) => <option key={value} value={value}>{label}</option>)}
              {accounts.map((a) => {
                const own = folders.filter((f) => f.account_id === a.id && !f.role)
                return own.length > 0 && <optgroup key={a.id} label={a.email}>{own.map((f) => <option key={f.id} value={`folder:${f.id}`}>{f.label}</option>)}</optgroup>
              })}
            </Select>
          </Field>
          <Field label="Account">
            <Select className="w-full" value={view.account ?? ''} onChange={(e) => {
              const account = e.target.value ? Number(e.target.value) : null
              // A folder belongs to one account.
              change({ account, ...(folder(view.view) && folder(view.view)!.account_id !== account ? { view: 'inbox' } : {}) })
            }}>
              <option value="">Every account</option>
              {accounts.map((a) => <option key={a.id} value={a.id}>{accountLabel(a, accounts)}</option>)}
            </Select>
          </Field>
          <Field label="Group by">
            <Select className="w-full" value={view.group} onChange={(e) => change({ group: e.target.value as View['group'] })}>
              {Object.entries(GROUPS).map(([value, label]) => <option key={value} value={value}>{label}</option>)}
            </Select>
          </Field>
          <Field label="Search for" hint={view.query ? 'A search looks in every folder except Spam and Trash' : undefined}>
            <input value={view.query} placeholder="Optional words" onChange={(e) => change({ query: e.target.value })} className={inputCls} />
          </Field>
        </div>
        <div className="border-t border-border pt-4"><FilterFields filter={view.filter} onChange={(part) => setView((v) => ({ ...v, filter: { ...v.filter, ...part } }))} /></div>
        <label className="flex items-center gap-2"><input type="checkbox" checked={view.start} onChange={(e) => change({ start: e.target.checked })} /> Open this view when Simple Mail starts</label>
      </form>
    </Modal>
  )
}
