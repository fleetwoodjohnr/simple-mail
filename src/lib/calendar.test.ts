import { describe, expect, it } from 'vitest'
import { dateValue, days, monthGrid, onDay, place, seconds, utcMidnight } from './calendar'

const at = (h: number, m = 0) => seconds(new Date(2026, 2, 10, h, m))
const event = (start: number, end: number) => ({ start, end, all_day: false })
const day = new Date(2026, 2, 10)

describe('calendar grid', () => {
  it('shows six weeks around a month', () => {
    const grid = monthGrid(new Date(2026, 2, 15))
    expect([grid.length, grid[0]!.getDay(), dateValue(grid[0]!), dateValue(grid[41]!)]).toEqual([42, 0, '2026-03-01', '2026-04-11'])
  })
  it('keeps an all-day event on its own dates in any time zone', () => {
    const e = { start: utcMidnight('2026-03-10'), end: utcMidnight('2026-03-12'), all_day: true }
    expect(days(e).map(dateValue)).toEqual(['2026-03-10', '2026-03-12'])
    expect([9, 10, 11, 12].map((d) => onDay(e, new Date(2026, 2, d)))).toEqual([false, true, true, false])
  })
  it('does not spill an event ending at midnight into the next day', () => {
    expect(onDay(event(at(22), at(24)), new Date(2026, 2, 11))).toBe(false)
  })
  it('puts overlapping events side by side', () => {
    const placed = place([event(at(9), at(10)), event(at(9, 30), at(11)), event(at(10, 15), at(11)), event(at(13), at(14))], day)
    expect(placed.map((p) => [p.column, p.columns])).toEqual([[0, 2], [1, 2], [0, 2], [0, 1]])
    expect([placed[0]!.top, placed[0]!.height]).toEqual([540, 60])
  })
})
