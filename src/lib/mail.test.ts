import { describe, expect, it } from 'vitest'
import type { Account, Body, Head } from './ipc'
import { appPasswordNote, arrange, filterQuery, NO_FILTER, folderLabel, answer, failedChecks, fromMailto, misleading, recipients } from './mail'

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
  expect(filterQuery({ unread: true, starred: false, attach: true, tag: 'to pay' })).toBe('is:unread has:attachment tag:"to pay"')
})

it('grouping keeps each group together and in order', () => {
  const now = new Date(2026, 11, 23, 12)
  const at = (days: number) => now.getTime() / 1000 - days * 86_400
  const row = (id: number, from: string, days: number, tags: string[] = []) => ({ id, from_addr: from, from_name: '', date: at(days), tags, nudge: false }) as never
  const rows = [row(1, 'a@x', 0), row(2, 'b@x', 1, ['work']), row(3, 'a@x', 40, ['home'])]
  const ids = (group: 'date' | 'sender' | 'tag') => arrange(rows, group, now).map((r) => r.id)
  expect(ids('date')).toEqual([1, 2, 3])
  expect(ids('sender')).toEqual([1, 3, 2])
  expect(ids('tag')).toEqual([3, 2, 1])
})

