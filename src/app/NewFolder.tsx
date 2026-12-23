import { useState } from 'react'
import { api, errorMessage, type Account, type Rule } from '../lib/ipc'
import { folderLabel } from '../lib/mail'
import { Btn, Field, Modal, inputCls } from '../ui'
import { reloadAll } from './actions'
import { set, toast } from './store'

/** A rule that files mail into `folder`, waiting for its condition. */
export const filingRule = (account: number, folder: string): Rule => ({ id: 0, name: '', enabled: true, account_id: account, all: true, conditions: [{ field: 'from', test: 'contains', value: '' }], actions: [{ kind: 'move', folder }] })

export function NewFolder({ account, onClose }: { account: Account; onClose: () => void }) {
  const [name, setName] = useState('')
  const [busy, setBusy] = useState(false)
  const [problem, setProblem] = useState('')
  const label = folderLabel(name)

  const create = async () => {
    if (!label || busy) return
    setBusy(true)
    setProblem('')
    try {
      await api.createFolder(account.id, name)
      await reloadAll()
      onClose()
      const ideas = await api.suggestions().catch(() => [])
      const fits = ideas.some((i) => i.rule.account_id === account.id && i.rule.actions.some((a) => 'folder' in a && a.folder === label))
      toast(
        `Folder “${label}” created`,
        fits ? { label: 'See suggested rules', run: () => set({ panel: 'rules', editing: null }) } : { label: 'Add a rule', run: () => set({ panel: 'rules', editing: filingRule(account.id, label) }) },
      )
    } catch (e) {
      setProblem(errorMessage(e))
      setBusy(false)
    }
  }

  return (
    <Modal open width={400} onOpenChange={(o) => !o && onClose()} title="New folder" description={account.email}>
      <form className="space-y-3 pb-2" onSubmit={(e) => (e.preventDefault(), void create())}>
        <Field label="Folder name" hint="Use / to put a folder inside another, such as Work/Clients"><input autoFocus value={name} onChange={(e) => setName(e.target.value)} className={inputCls} /></Field>
        {problem && <p role="alert" className="select-text text-[12.5px] text-danger">{problem}</p>}
        <div className="flex justify-end gap-2">
          <Btn onClick={onClose}>Cancel</Btn>
          <Btn type="submit" variant="primary" disabled={!label || busy}>{busy ? 'Creating…' : 'Create folder'}</Btn>
        </div>
      </form>
    </Modal>
  )
}
