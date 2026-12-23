// Where events fall on the grid. All-day events are dates stored as UTC midnights; timed events
// are moments shown in local time.
export interface Timed { start: number; end: number; all_day: boolean }

export const dayStart = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate())
export const addDays = (d: Date, n: number) => new Date(d.getFullYear(), d.getMonth(), d.getDate() + n)
export const seconds = (d: Date) => Math.floor(d.getTime() / 1000)

const utcDate = (at: number) => {
  const d = new Date(at * 1000)
  return new Date(d.getUTCFullYear(), d.getUTCMonth(), d.getUTCDate())
}

/** The first day an event is on and the day after the last. */
export function days(e: Timed): [Date, Date] {
  const first = e.all_day ? utcDate(e.start) : dayStart(new Date(e.start * 1000))
  const after = e.all_day ? utcDate(e.end) : addDays(new Date(Math.max(e.start, e.end - 1) * 1000), 1)
  return [first, after > first ? after : addDays(first, 1)]
}

export const onDay = (e: Timed, day: Date) => {
  const [first, after] = days(e)
  return first <= day && day < after
}

/** Six weeks starting on the Sunday on or before the first of the month. */
export function monthGrid(month: Date): Date[] {
  const first = new Date(month.getFullYear(), month.getMonth(), 1)
  const start = addDays(first, -first.getDay())
  return Array.from({ length: 42 }, (_, i) => addDays(start, i))
}

export const weekOf = (day: Date) => Array.from({ length: 7 }, (_, i) => addDays(day, i - day.getDay()))

export interface Placed<T> { event: T; top: number; height: number; column: number; columns: number }

/** Side by side where events overlap. `top` and `height` are minutes within the day. */
export function place<T extends Timed>(events: T[], day: Date): Placed<T>[] {
  const from = seconds(day)
  const to = seconds(addDays(day, 1))
  const spans = events
    .filter((e) => !e.all_day && onDay(e, day))
    .map((event) => {
      const top = (Math.max(event.start, from) - from) / 60
      return { event, top, height: Math.max(20, (Math.min(event.end, to) - from) / 60 - top), column: 0, columns: 1 }
    })
    .sort((a, b) => a.top - b.top || b.height - a.height)
  let cluster: typeof spans = []
  let ends: number[] = []
  const finish = () => {
    for (const p of cluster) p.columns = ends.length
    cluster = []
    ends = []
  }
  for (const p of spans) {
    if (cluster.length && p.top >= Math.max(...ends)) finish()
    let column = ends.findIndex((end) => end <= p.top)
    if (column < 0) column = ends.length
    ends[column] = p.top + p.height
    p.column = column
    cluster.push(p)
  }
  finish()
  return spans
}

const pad = (n: number) => String(n).padStart(2, '0')
/** For `<input type="date">`. */
export const dateValue = (d: Date) => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`
/** For `<input type="datetime-local">`. */
export const timeValue = (at: number) => {
  const d = new Date(at * 1000)
  return `${dateValue(d)}T${pad(d.getHours())}:${pad(d.getMinutes())}`
}
/** A date input back to the UTC midnight that names that date. */
export const utcMidnight = (value: string) => Date.parse(`${value}T00:00:00Z`) / 1000
