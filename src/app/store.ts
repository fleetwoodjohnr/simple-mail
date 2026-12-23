// What is on screen. The database in Rust is the truth; this is a view of it.
import { create } from 'zustand'
import type { Account, Calendar, Draft, Folder, Tag, Head, Outgoing, Rule, Row, Settings, UpdateStatus } from '../lib/ipc'
import { NO_FILTER, type Filter, type Group } from '../lib/mail'
import type { ThemePref } from './theme'
import type { AccentId } from './accents'

export type Panel = null | 'add-account' | 'settings' | 'rules' | 'palette' | 'shortcuts'

export type Dialog =
  | { kind: 'new-folder'; account: Account }
  | { kind: 'rename-folder' | 'delete-folder'; folder: Folder }
  | { kind: 'new-tag'; ids?: number[] }
  | { kind: 'rename-tag' | 'delete-tag'; tag: string }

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
  /** `mail` or `calendar`. */
  mode: 'mail' | 'calendar'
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
  panel: Panel
  settingsTab: string
  editing: Rule | null
  status: Record<number, { state: string; error: string }>
  toasts: Toast[]
  theme: ThemePref
  accent: AccentId
  update: UpdateStatus | null
  /** Goes up when the calendar changed. */
  calendarVersion: number
}

export const useApp = create<State>(() => ({
  ready: false, version: '', keyring: true, autostart: false, accounts: [], settings: null, folders: [], tags: [], filter: NO_FILTER, group: (localStorage.getItem('simple-mail-group') as Group | null) ?? 'none', dialog: null, calendars: [],
  mode: 'mail', view: 'inbox', account: null, query: '', rows: [], limit: 300, selected: [], cursor: null, open: null, thread: [],
  drafts: [], outbox: [], composing: null, panel: null, settingsTab: 'general', editing: null, status: {}, toasts: [],
  theme: 'system', accent: 'blue', update: null, calendarVersion: 0,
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
