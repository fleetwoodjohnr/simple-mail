import { describe, expect, it } from 'vitest'
import type { Account, Body, Head, Row } from './ipc'
import { appPasswordNote, arrange, filterChips, filterQuery, groupOf, lookOf, NO_FILTER, readViews, sameLook, splitRecipients, starterViews, validRecipient, viewsFollowFolders, viewsFollowTag, type View, folderLabel, answer, failedChecks, fromMailto, misleading, recipients } from './mail'

const account = { id: 1, email: 'me@x.com' } as Account
const head = {
  id: 7, from_name: 'Ann, A.', from_addr: 'ann@y.com', recipients: 'Me <ME@x.com>, bob@z.com', cc: '"Cy, C" <cy@z.com>, ann@y.com',
  subject: 're: plans', message_id: 'm1@y',
} as Head
const body = { text: 'a <b>\nsecond', reply_to: '', references: ['m0@y'] } as Body

describe('answers', () => {
  it('keeps quoted commas together', () => expect(recipients('"Cy, C" <cy@z.com>; d@e.f,')).toEqual(['"Cy, C" <cy@z.com>', 'd@e.f']))
  it('replies to all without repeating anyone or oneself', () => {
    const d = answer('all', head, body, account, 'today')
    expect(d.to).toBe('"Ann, A." <ann@y.com>')
    expect(d.cc).toBe('bob@z.com, "Cy, C" <cy@z.com>')
    expect(d.subject).toBe('re: plans')
    expect(d.references).toEqual(['m0@y', 'm1@y'])
    expect(d.html).toContain('a &lt;b&gt;<br>second')
  })
  it('reads mailto links', () => {
    const d = fromMailto('mailto:a@b.c?subject=Hi%20there&body=1%0A<i>&cc=d@e.f', 1)
    expect([d.to, d.cc, d.subject, d.html]).toEqual(['a@b.c', 'd@e.f', 'Hi there', '1<br>&lt;i&gt;'])
  })
})

describe('warnings', () => {
  it('notices a link that names another site', () => {
    expect(misleading('www.mybank.com', 'https://evil.example/login')).toBe(true)
    expect(misleading('https://mybank.com/x', 'https://mybank.com.evil.example')).toBe(true)
    expect(misleading('mybank.com', 'https://secure.mybank.com/y')).toBe(false)
    expect(misleading('Click here', 'https://evil.example')).toBe(false)
  })
  it('reads failed sender checks', () => expect(failedChecks('spf=pass dkim=fail dmarc=softfail')).toEqual(['DKIM', 'DMARC']))
})

it('a Gmail app password is recognised, and another password is not', () => {
  expect(appPasswordNote('abcd efgh ijkl mnop')?.state).toBe('ok')
  expect(appPasswordNote('abcd efgh')?.state).toBe('typing')
  expect(appPasswordNote('Summer2026!')?.state).toBe('wrong')
  expect(appPasswordNote('')).toBeNull()
})

it('a typed folder name reads the way folders are listed', () => {
  expect(folderLabel(' Work//Clients / ')).toBe('Work / Clients')
  expect(folderLabel(' / ')).toBe('')
})

it('a filter is written in search words', () => {
  expect(filterQuery(NO_FILTER)).toBe('')
  expect(filterQuery({ ...NO_FILTER, read: 'unread', attach: true, tag: 'to pay' })).toBe('is:unread has:attachment tag:"to pay"')
  const all = { ...NO_FILTER, importance: 'low', waiting: true, kind: 'list', from: ' an"n ', newer: '7', older: '30', larger: '5' } as const
  expect(filterQuery(all)).toBe('is:low is:waiting is:list from:"ann" newer:7d older:30d larger:5')
  expect(filterChips(all).map((c) => c.label)).toContain('Older than 30 days')
})

it('grouping keeps each group together and in order', () => {
  const now = new Date(2026, 11, 23, 12)
  const at = (days: number) => now.getTime() / 1000 - days * 86_400
  const row = (id: number, from: string, days: number, tags: string[] = []) => ({ id, from_addr: from, from_name: '', date: at(days), tags, nudge: false }) as never
  const rows = [row(1, 'a@x', 0), row(2, 'b@x', 1, ['work']), row(3, 'a@x', 40, ['home'])]
  const ids = (group: 'date' | 'sender' | 'tag') => arrange(rows, group, { now }).map((r) => r.id)
  expect(ids('date')).toEqual([1, 2, 3])
  expect(ids('sender')).toEqual([1, 3, 2])
  expect(ids('tag')).toEqual([3, 2, 1])
})


it('mail is grouped by company, importance, unread and kind', () => {
  const row = (id: number, from_addr: string, more: Partial<Row> = {}) => ({ id, from_addr, from_name: '', tags: [], date: 0, level: 1, kind: 'person', unread: false, ...more }) as unknown as Row
  const rows = [row(1, 'a@one.test'), row(2, 'b@two.test', { level: 2, kind: 'list' }), row(3, 'c@One.test', { level: 0, unread: true })]
  const ids = (group: 'company' | 'importance' | 'read' | 'kind') => arrange(rows, group).map((r) => r.id)
  expect(ids('company')).toEqual([1, 3, 2])
  expect(ids('importance')).toEqual([2, 1, 3])
  expect(ids('read')).toEqual([3, 1, 2])
  expect(ids('kind')).toEqual([1, 3, 2])
  expect(groupOf(rows[2]!, 'company').name).toBe('one.test')
  expect(groupOf(rows[0]!, 'account', { accounts: new Map() }).name).toBe('')
})

describe('saved views', () => {
  const view = (more: Partial<View>): View => ({ id: '1', name: 'Work', view: 'inbox', account: null, query: '', filter: NO_FILTER, group: 'none', start: false, ...more })
  const accounts = [{ id: 1, email: 'me@gmail.com', provider: 'google' }, { id: 2, email: 'me@outlook.com', provider: 'outlook' }] as Account[]

  it('each account gets one of its own, once', () => {
    const first = starterViews(accounts, [], [])!
    expect(first.views.map((v) => [v.name, v.account])).toEqual([['Gmail', 1], ['Outlook', 2]])
    expect(starterViews(accounts, [], first.seeded)).toBeNull() // deleted ones stay deleted
    const two = [...accounts, { id: 3, email: 'other@gmail.com', provider: 'google' } as Account]
    expect(starterViews(two, first.views, first.seeded)!.views.at(-1)!.name).toBe('other@gmail.com')
  })
  it('follow a tag or folder that is renamed or deleted', () => {
    const tagged = [view({ filter: { ...NO_FILTER, tag: 'work' } }), view({ view: 'folder:7' })]
    expect(viewsFollowTag(tagged, 'work', 'job')[0]!.filter.tag).toBe('job')
    expect(viewsFollowTag(tagged, 'work', null)[0]!.filter.tag).toBe('')
    expect(viewsFollowFolders(tagged, [7]).map((v) => v.view)).toEqual(['inbox', 'inbox'])
  })
  it('survive settings from another version, and notice a change', () => {
    const [read] = readViews([{ id: '1', name: 'Old', group: 'gone', filter: { tag: 'x' } }, { name: 'broken' }, null])
    expect(read).toMatchObject({ view: 'inbox', group: 'none', filter: { ...NO_FILTER, tag: 'x' } })
    expect(sameLook(view({}), view({ name: 'Other' }))).toBe(true)
    expect(sameLook(view({}), view({ group: 'date' }))).toBe(false)
    expect(lookOf(view({ view: 'tag:work' }))).toMatchObject({ view: 'all', filter: { tag: 'work' } })
  })
})

it('recipients become chips when they are finished', () => {
  expect(splitRecipients('ann@x.test')).toEqual({ done: [], typing: 'ann@x.test' })
  expect(splitRecipients('ann@x.test, bo')).toEqual({ done: ['ann@x.test'], typing: 'bo' })
  expect(splitRecipients('"Lee, Ann" <ann@x.test>;')).toEqual({ done: ['"Lee, Ann" <ann@x.test>'], typing: '' })
  expect(splitRecipients('"Lee, ').done).toEqual([])
  expect(validRecipient('Ann <ann@x.test>')).toBe(true)
  for (const bad of ['ann', 'ann@', 'ann@x', 'a b@x.test']) expect(validRecipient(bad), bad).toBe(false)
})
