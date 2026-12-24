// Naming and deleting folders and tags.
import { useState, type ReactNode } from 'react'
import { api, errorMessage, type Account, type Folder, type Rule } from '../lib/ipc'
import { folderLabel, viewsFollowFolders, viewsFollowTag } from '../lib/mail'
import { Btn, Field, Modal, inputCls } from '../ui'
import { act, attempt, reloadAll, saveView, savedViews, setFilter, setViews, show } from './actions'
import { ViewDialog } from './Views'
import { get, set, toast, useApp } from './store'

/** A rule that files mail into `folder`, waiting for its condition. */
export const filingRule = (account: number, folder: string): Rule => ({ id: 0, name: '', enabled: true, account_id: account, all: true, conditions: [{ field: 'from', test: 'contains', value: '' }], actions: [{ kind: 'move', folder }] })

const close = () => set({ dialog: null })
const rulesOff = (n: number) => (n ? `. ${n === 1 ? '1 rule that used it was' : `${n} rules that used it were`} turned off` : '')

/** Runs the change and closes; a failure stays in the dialog to be read. */
function useChange(work: () => Promise<void>) {
  const [busy, setBusy] = useState(false)
  const [problem, setProblem] = useState('')
  const run = async () => {
    if (busy) return
    setBusy(true)
    setProblem('')
    try {
      await work()
    } catch (e) {
      setProblem(errorMessage(e))
      setBusy(false)
    }
  }
  return { busy, run, problem: problem && <p role="alert" className="select-text text-[12.5px] text-danger">{problem}</p> }
}

function NameDialog({ title, description, label, hint, initial = '', action, submit }: { title: string; description?: string; label: string; hint?: string; initial?: string; action: string; submit: (name: string) => Promise<void> }) {
  const [name, setName] = useState(initial)
  const change = useChange(() => submit(name))
  return (
    <Modal open width={400} onOpenChange={(o) => !o && close()} title={title} description={description}>
      <form className="space-y-3 pb-2" onSubmit={(e) => (e.preventDefault(), name.trim() && void change.run())}>
        <Field label={label} hint={hint}><input autoFocus value={name} onChange={(e) => setName(e.target.value)} className={inputCls} /></Field>
        {change.problem}
        <div className="flex justify-end gap-2">
          <Btn onClick={close}>Cancel</Btn>
          <Btn type="submit" variant="primary" disabled={!name.trim() || change.busy}>{change.busy ? 'Working…' : action}</Btn>
        </div>
      </form>
    </Modal>
  )
}

function Confirm({ title, action, submit, children }: { title: string; action: string; submit: () => Promise<void>; children: ReactNode }) {
  const change = useChange(submit)
  return (
    <Modal open width={420} onOpenChange={(o) => !o && close()} title={title}>
      <div className="space-y-3 pb-2">
        <div className="space-y-1.5 leading-relaxed text-text-2">{children}</div>
        {change.problem}
        <div className="flex justify-end gap-2">
          <Btn onClick={close}>Cancel</Btn>
          <Btn variant="danger" disabled={change.busy} onClick={() => void change.run()}>{change.busy ? 'Working…' : action}</Btn>
        </div>
      </div>
    </Modal>
  )
}

function NewFolder({ account }: { account: Account }) {
  return (
    <NameDialog
      title="New folder"
      description={account.email}
      label="Folder name"
      hint="Use / to put a folder inside another, such as Work/Clients"
      action="Create folder"
      submit={async (name) => {
        const label = folderLabel(name)
        await api.createFolder(account.id, name)
        await reloadAll()
        close()
        const ideas = (await api.analyze(account.id).catch(() => null))?.suggestions ?? []
        const fits = ideas.some((i) => i.rule.account_id === account.id && i.rule.actions.some((a) => 'folder' in a && a.folder === label))
        toast(
          `Folder “${label}” created`,
          fits ? { label: 'See suggested rules', run: () => set({ mode: 'rules' }) } : { label: 'Add a rule', run: () => set({ editing: filingRule(account.id, label) }) },
        )
      }}
    />
  )
}

function DeleteFolder({ folder }: { folder: Folder }) {
  // Filtered here, not in the selector: a selector that builds a new list every time never settles.
  const folders = useApp((s) => s.folders)
  const inside = folders.filter((f) => f.account_id === folder.account_id && f.label.startsWith(`${folder.label} / `))
  const gmail = useApp((s) => /^imap\.(gmail|googlemail)\.com$/i.test(s.accounts.find((a) => a.id === folder.account_id)?.imap.host ?? ''))
  return (
    <Confirm
      title={`Delete “${folder.label}”?`}
      action="Delete folder"
      submit={async () => {
        const off = await api.deleteFolder(folder.id)
        await setViews(viewsFollowFolders(savedViews(), [folder, ...inside].map((f) => f.id)))
        if ([folder, ...inside].some((f) => get().view === `folder:${f.id}`)) show('inbox')
        await reloadAll()
        close()
        toast(`Folder deleted${rulesOff(off)}`)
      }}
    >
      {inside.length > 0 && <p>{inside.length === 1 ? 'The folder inside it is' : `The ${inside.length} folders inside it are`} deleted too.</p>}
      <p>{gmail ? 'Its mail is not deleted: it stays in All Mail.' : 'Its mail is not deleted: it moves to Trash.'}</p>
      <p>Rules that file into it are turned off.</p>
    </Confirm>
  )
}

export function Dialogs() {
  const dialog = useApp((s) => s.dialog)
  if (!dialog) return null
  switch (dialog.kind) {
    case 'new-folder':
      return <NewFolder account={dialog.account} />
    case 'rename-folder':
      return (
        <NameDialog
          title="Rename folder"
          label="Folder name"
          hint="Use / to put it inside another folder, such as Work/Clients"
          initial={dialog.folder.label.replaceAll(' / ', '/')}
          action="Rename"
          submit={async (name) => {
            await api.renameFolder(dialog.folder.id, name)
            await reloadAll()
            close()
            toast('Folder renamed')
          }}
        />
      )
    case 'delete-folder':
      return <DeleteFolder folder={dialog.folder} />
    case 'new-tag':
      return (
        <NameDialog
          title="New tag"
          description="Tags are kept on this computer."
          label="Tag name"
          action="Create tag"
          submit={async (name) => {
            const tag = await api.createTag(name)
            close()
            if (dialog.ids) await act({ kind: 'tag', tag }, dialog.ids)
            await reloadAll()
          }}
        />
      )
    case 'rename-tag':
      return (
        <NameDialog
          title="Rename tag"
          label="Tag name"
          initial={dialog.tag}
          action="Rename"
          submit={async (name) => {
            await api.renameTag(dialog.tag, name)
            await setViews(viewsFollowTag(savedViews(), dialog.tag, name.trim()))
            close()
            if (get().view === `tag:${dialog.tag}`) show(`tag:${name.trim()}`)
            else if (get().filter.tag === dialog.tag) setFilter({ tag: name.trim() })
            await attempt(reloadAll)
          }}
        />
      )
    case 'view':
      return <ViewDialog initial={dialog.view} isNew={dialog.isNew} />
    case 'rename-view':
      return (
        <NameDialog
          title="Rename view"
          label="View name"
          initial={dialog.view.name}
          action="Rename"
          submit={async (name) => {
            await saveView({ ...dialog.view, name: name.trim() })
            close()
          }}
        />
      )
    case 'delete-tag':
      return (
        <Confirm
          title={`Delete the tag “${dialog.tag}”?`}
          action="Delete tag"
          submit={async () => {
            const off = await api.deleteTag(dialog.tag)
            await setViews(viewsFollowTag(savedViews(), dialog.tag, null))
            close()
            if (get().view === `tag:${dialog.tag}`) show('inbox')
            else if (get().filter.tag === dialog.tag) setFilter({ tag: '' })
            await attempt(reloadAll)
            toast(`Tag deleted${rulesOff(off)}`)
          }}
        >
          <p>It is taken off all mail that has it. The mail itself stays where it is.</p>
        </Confirm>
      )
  }
}
