// What is on screen. The database in Rust is the truth; this is a view of it.
import { create } from 'zustand'
import type { Account, Calendar, Draft, Folder, Tag, Head, Outgoing, Rule, Row, Settings, UpdateStatus } from '../lib/ipc'
import { GROUPS, NO_FILTER, type Filter, type Group, type View } from '../lib/mail'
import type { ThemePref } from './theme'
import type { AccentId } from './accents'

export type Panel = null | 'add-account' | 'settings' | 'run-rules' | 'palette' | 'shortcuts'

export type Dialog =
  | { kind: 'new-folder'; account: Account }
  | { kind: 'rename-folder' | 'delete-folder'; folder: Folder }
  | { kind: 'new-tag'; ids?: number[] }
  | { kind: 'rename-tag' | 'delete-tag'; tag: string }
  | { kind: 'view'; view: View; isNew: boolean }
  | { kind: 'rename-view'; view: View }

export type Density = 'spacious' | 'compact'

export interface Toast { id: number; text: string; action?: { label: string; run: () => unknown } }

export interface State {
  ready: boolean
  version: string
  keyring: boolean
  autostart: boolean
  accounts: Account[]
  settings: Settings | null
  folders: Folder[]
  tags: Tag[]
  /** Narrows the list on screen; reset when another view is opened. */
  filter: Filter
  group: Group
  dialog: Dialog | null
  calendars: Calendar[]
  mode: 'mail' | 'calendar' | 'rules' | 'report'
  /** The saved view that is open, if one is. */
  savedView: string | null
  density: Density
  view: string
  account: number | null
  query: string
  rows: Row[]
  limit: number
  /** Selected conversations, by row id. */
  selected: number[]
  /** The row under the cursor. */
  cursor: number | null
  open: number | null
  thread: Head[]
  drafts: Draft[]
  outbox: Outgoing[]
  composing: Draft | null
  composer: 'docked' | 'expanded' | 'minimized'
  panel: Panel
  settingsTab: string
  /** The rule in the editor, which opens over anything. */
  editing: Rule | null
  /** Rules picked to run; all that are on when empty. */
  running: number[]
  status: Record<number, { state: string; error: string }>
  toasts: Toast[]
  theme: ThemePref
  accent: AccentId
  update: UpdateStatus | null
  /** Goes up when mail, rules or ratings changed. */
  mailVersion: number
  /** Goes up when the calendar changed. */
  calendarVersion: number
}

/** The grouping used outside saved views. */
export function storedGroup(): Group {
  const v = localStorage.getItem('simple-mail-group')
  return v && v in GROUPS ? (v as Group) : 'none'
}

export const useApp = create<State>(() => ({
  ready: false, version: '', keyring: true, autostart: false, accounts: [], settings: null, folders: [], tags: [], filter: NO_FILTER, group: storedGroup(), dialog: null, calendars: [],
  mode: 'mail', savedView: null, density: localStorage.getItem('simple-mail-density') === 'compact' ? 'compact' : 'spacious', view: 'inbox', account: null, query: '', rows: [], limit: 300, selected: [], cursor: null, open: null, thread: [],
  drafts: [], outbox: [], composing: null, composer: 'docked', panel: null, settingsTab: 'general', editing: null, running: [], status: {}, toasts: [],
  theme: 'system', accent: 'blue', update: null, mailVersion: 0, calendarVersion: 0,
}))

export const set = useApp.setState
export const get = useApp.getState

let toastId = 0
export function toast(text: string, action?: Toast['action'], seconds = action ? 10 : 5) {
  const id = ++toastId
  set((s) => ({ toasts: [...s.toasts.slice(-2), { id, text, action }] }))
  setTimeout(() => dismissToast(id), seconds * 1000)
}
export const dismissToast = (id: number) => set((s) => ({ toasts: s.toasts.filter((t) => t.id !== id) }))
