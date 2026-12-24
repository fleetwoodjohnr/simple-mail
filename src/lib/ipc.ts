// Every call into the Rust side, with the shapes it sends.
import { invoke } from '@tauri-apps/api/core'

export interface Server { host: string; port: number; security: 'tls' | 'starttls' | 'plain' }
export interface Account {
  id: number; email: string; name: string; provider: string; color: string; signature: string
  username: string; auth: 'password' | 'microsoft' | 'google'; imap: Server; smtp: Server; saves_sent: boolean
}
export interface Tag { name: string; color: string }
export interface Folder { id: number; account_id: number; name: string; label: string; role: string; unread: number }
export interface Row {
  id: number; account_id: number; thread: string; subject: string; from_name: string; from_addr: string; recipients: string
  date: number; snippet: string; count: number; unread: boolean; flagged: boolean; attach: boolean; answered: boolean; nudge: boolean; tags: string[]
  kind: Kind
  /** 0 can wait, 1 normal, 2 important. */
  level: number
}
export type Kind = 'person' | 'list' | 'automated'
/** A conversation in the inbox report. */
export interface Item extends Row { reasons: string[]; summary: string; waiting: boolean; unsubscribe: boolean }
export interface Head {
  id: number; account_id: number; from_name: string; from_addr: string; recipients: string; cc: string; date: number
  subject: string; snippet: string; message_id: string; unread: boolean; flagged: boolean; attach: boolean; role: string
  unsubscribe: string; auth: string; tags: string[]
}
export interface Attachment { index: number; name: string; mime: string; size: number; risky: boolean }
export interface Body {
  html: string; text: string; plain: boolean; blocked: number; attachments: Attachment[]; invite: string | null
  reply_to: string; references: string[]
}
export interface Invite {
  summary: string; location: string; start: number; end: number; all_day: boolean
  organizer: string; attendees: string[]; cancelled: boolean
}
export interface Message { body: Body; event: Invite | null }
export type Action =
  | { kind: 'read' | 'star'; on: boolean }
  | { kind: 'archive' | 'trash' | 'spam' | 'inbox' | 'delete' }
  | { kind: 'move' | 'label'; folder: number }
  | { kind: 'snooze'; until: number }
  | { kind: 'tag' | 'untag'; tag: string }
export interface Attach { name: string; mime: string; data: string }
export interface Draft {
  id: number | null; account_id: number; to: string; cc: string; bcc: string; subject: string; html: string; text: string
  attachments: Attach[]; in_reply_to: string | null; references: string[]; reply_to_id: number | null
  remind_days: number | null; calendar: string | null
}
export interface Outgoing { id: number; to: string; subject: string; send_at: number; error: string }
export type Field = 'from' | 'to' | 'subject' | 'body' | 'list' | 'attachment' | 'size' | 'age'
export type Test = 'contains' | 'lacks' | 'is' | 'ends' | 'over' | 'under'
export interface Condition { field: Field; test: Test; value: string }
export type Do = { kind: 'move' | 'label'; folder: string } | { kind: 'tag'; tag: string } | { kind: 'archive' | 'trash' | 'read' | 'star' | 'silence' }
export interface Rule { id: number; name: string; enabled: boolean; account_id: number | null; all: boolean; conditions: Condition[]; actions: Do[] }
/** `ids`: the inbox messages it would act on now. */
export interface Suggestion { key: string; detail: string; ids: number[]; samples: string[]; rule: Rule }
export interface Analysis {
  total: number; unread: number; old: number; people: number; lists: number; automated: number; ruled: number
  senders: { addr: string; name: string; kind: Kind; count: number; opened: number }[]; suggestions: Suggestion[]
}
export interface Ran { total: number; rules: [number, number][] }
export interface Template { name: string; body: string }
export interface Settings {
  download_days: number; undo_send_seconds: number; notifications: boolean; images: boolean; image_senders: string[]
  templates: Template[]; views: unknown[]; views_seeded: number[]; microsoft_client: string; google_client: string; google_secret: string; background: boolean
  updates: boolean; update_seen: number; update_checked: number
}
export interface Calendar {
  id: number; account_id: number | null; kind: 'local' | 'dav' | 'graph' | 'ics'; url: string; name: string
  color: string; readonly: boolean; enabled: boolean; error: string
}
export interface Occurrence {
  event: number; calendar: number; summary: string; location: string; description: string; start: number; end: number
  all_day: boolean; original: number; repeat: string; readonly: boolean; color: string; attendees: string[]
  organizer: string; alarm: number | null
}
export interface EventInput {
  calendar: number; event: number | null; original: number; summary: string; location: string; description: string
  start: number; end: number; all_day: boolean; repeat: string; attendees: string[]; alarm: number | null
}
export interface Startup {
  version: string; accounts: Account[]; settings: Settings; keyring: boolean; autostart: boolean; compose: string | null
}
export interface UpdateStatus { version: string | null; state: 'none' | 'restart' | 'install' | 'notify'; note: string | null }

export const api = {
  startup: () => invoke<Startup>('startup'),
  quit: () => invoke<void>('quit'),
  accounts: () => invoke<Account[]>('accounts'),
  discover: (email: string, provider: string) => invoke<Account>('discover', { email, provider }),
  addAccount: (account: Account, password: string) => invoke<number>('add_account', { account, password }),
  addOauthAccount: (account: Account) => invoke<number>('add_oauth_account', { account }),
  updateAccount: (id: number, name: string, color: string, signature: string) => invoke<void>('update_account', { id, name, color, signature }),
  removeAccount: (id: number) => invoke<void>('remove_account', { id }),
  folders: () => invoke<Folder[]>('folders'),
  renameFolder: (id: number, name: string) => invoke<void>('rename_folder', { id, name }),
  deleteFolder: (id: number) => invoke<number>('delete_folder', { id }),
  tags: () => invoke<Tag[]>('tags'),
  createTag: (name: string) => invoke<string>('create_tag', { name }),
  setTagColor: (name: string, color: string) => invoke<void>('set_tag_color', { name, color }),
  renameTag: (name: string, to: string) => invoke<void>('rename_tag', { name, to }),
  deleteTag: (name: string) => invoke<number>('delete_tag', { name }),
  createFolder: (account: number, name: string) => invoke<void>('create_folder', { account, name }),
  list: (view: string, account: number | null, query: string, filter: string, limit: number) => invoke<Row[]>('list', { view, account, query, filter, limit }),
  thread: (id: number) => invoke<Head[]>('thread', { id }),
  message: (id: number, dark: boolean, images: boolean, proxy: string) => invoke<Message>('message', { id, dark, images, proxy }),
  saveAttachment: (id: number, index: number) => invoke<string>('save_attachment', { id, index }),
  act: (ids: number[], action: Action) => invoke<number>('act', { ids, action }),
  undo: () => invoke<boolean>('undo'),
  opened: (id: number) => invoke<void>('opened', { id }),
  unsubscribe: (id: number) => invoke<string | null>('unsubscribe', { id }),
  trustSender: (address: string) => invoke<void>('trust_sender', { address }),
  refresh: () => invoke<void>('refresh'),
  contacts: (text: string) => invoke<[string, string][]>('contacts', { text }),
  saveDraft: (draft: Draft) => invoke<number>('save_draft', { draft }),
  drafts: () => invoke<Draft[]>('drafts'),
  deleteDraft: (id: number) => invoke<void>('delete_draft', { id }),
  send: (draft: Draft, at: number | null) => invoke<number>('send', { draft, at }),
  outbox: () => invoke<Outgoing[]>('outbox'),
  unsend: (id: number) => invoke<Draft>('unsend', { id }),
  forwarded: (id: number) => invoke<Attach[]>('forwarded', { id }),
  rules: () => invoke<Rule[]>('rules'),
  /** Returns the rule's id. */
  saveRule: (rule: Rule) => invoke<number>('save_rule', { rule }),
  runRules: (ids: number[], account: number | null, dry: boolean) => invoke<Ran>('run_rules', { ids, account, dry }),
  deleteRule: (id: number) => invoke<void>('delete_rule', { id }),
  previewRule: (rule: Rule) => invoke<[number, Head[]]>('preview_rule', { rule }),
  analyze: (account: number | null) => invoke<Analysis>('analyze', { account }),
  report: (account: number | null, days: number | null) => invoke<Item[]>('report', { account, days }),
  setImportance: (address: string, important: boolean | null) => invoke<void>('set_importance', { address, important }),
  dismissSuggestion: (key: string) => invoke<void>('dismiss_suggestion', { key }),
  settings: () => invoke<Settings>('settings'),
  setSettings: (settings: Settings) => invoke<void>('set_settings', { settings }),
  setAutostart: (enabled: boolean) => invoke<void>('set_autostart', { enabled }),
  calendars: () => invoke<Calendar[]>('calendars'),
  setCalendar: (id: number, name: string, color: string, enabled: boolean) => invoke<void>('set_calendar', { id, name, color, enabled }),
  removeCalendar: (id: number) => invoke<void>('remove_calendar', { id }),
  syncCalendars: () => invoke<void>('sync_calendars'),
  occurrences: (from: number, to: number) => invoke<Occurrence[]>('occurrences', { from, to }),
  saveEvent: (input: EventInput) => invoke<void>('save_event', { input }),
  deleteEvent: (id: number, original: number | null) => invoke<void>('delete_event', { id, original }),
  respond: (id: number, status: 'ACCEPTED' | 'TENTATIVE' | 'DECLINED', calendar: number | null) => invoke<void>('respond', { id, status, calendar }),
  addLocalCalendar: (name: string) => invoke<void>('add_local_calendar', { name }),
  subscribeCalendar: (url: string, name: string) => invoke<void>('subscribe_calendar', { url, name }),
  addDavCalendars: (url: string, user: string, password: string) => invoke<number>('add_dav_calendars', { url, user, password }),
  connectGoogleCalendar: (account: number) => invoke<number>('connect_google_calendar', { account }),
  openUrl: (url: string) => invoke<void>('open_url', { url }),
  setDefaultMail: () => invoke<void>('set_default_mail'),
  updateCheck: (automatic: boolean) => invoke<UpdateStatus | null>('update_check', { automatic }),
  updateApply: () => invoke<void>('update_apply'),
}

export const errorMessage = (e: unknown) => (typeof e === 'object' && e && 'message' in e ? String((e as { message: unknown }).message) : String(e))
