const time = new Intl.DateTimeFormat(undefined, { hour: 'numeric', minute: '2-digit' })
const day = new Intl.DateTimeFormat(undefined, { month: 'short', day: 'numeric' })
const year = new Intl.DateTimeFormat(undefined, { year: 'numeric', month: 'short', day: 'numeric' })
const full = new Intl.DateTimeFormat(undefined, { weekday: 'short', year: 'numeric', month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' })

/** A list date: the time today, the day this year, the whole date before that. */
export function when(seconds: number, now = new Date()): string {
  const d = new Date(seconds * 1000)
  if (d.toDateString() === now.toDateString()) return time.format(d)
  return d.getFullYear() === now.getFullYear() ? day.format(d) : year.format(d)
}
export const fullDate = (seconds: number) => full.format(new Date(seconds * 1000))
const hour = new Intl.DateTimeFormat(undefined, { hour: 'numeric' })
export const hourLabel = (h: number) => hour.format(new Date(2026, 0, 1, h))
export const clock = (seconds: number) => time.format(new Date(seconds * 1000))

export function size(bytes: number): string {
  if (bytes < 1000) return `${bytes} B`
  const units = ['kB', 'MB', 'GB']
  let n = bytes / 1000
  let u = 0
  while (n >= 1000 && u < units.length - 1) {
    n /= 1000
    u++
  }
  return `${n < 10 ? n.toFixed(1) : Math.round(n)} ${units[u]}`
}

export const initials = (name: string) =>
  name
    .replace(/[^\p{L}\p{N}\s@.]/gu, '')
    .split(/[\s@.]+/)
    .filter(Boolean)
    .slice(0, 2)
    .map((w) => w[0]!.toUpperCase())
    .join('')
