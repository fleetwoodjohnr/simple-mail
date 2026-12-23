import { useEffect, useRef, useState } from 'react'
import { ChevronLeft, ChevronRight, Plus, RefreshCw, TriangleAlert } from 'lucide-react'
import { api, type Calendar, type EventInput, type Occurrence } from '../lib/ipc'
import { clock, hourLabel } from '../lib/format'
import { addDays, dateValue, dayStart, days, monthGrid, onDay, place, seconds, timeValue, utcMidnight, weekOf } from '../lib/calendar'
import { Btn, Field, IconBtn, Modal, Segmented, cx, inputCls } from '../ui'
import { attempt, reloadCalendars } from './actions'
import { set, useApp } from './store'

type Span = 'month' | 'week' | 'day' | 'agenda'
const HOUR = 48
const colorOf = (o: { color: string }) => o.color || 'var(--accent)'
const blank = (day: Date, hour = 9): Occurrence => ({
  event: 0, calendar: 0, summary: '', location: '', description: '', start: seconds(day) + hour * 3600, end: seconds(day) + (hour + 1) * 3600,
  all_day: false, original: 0, repeat: '', readonly: false, color: '', attendees: [], organizer: '', alarm: 10,
})

export function CalendarSidebar() {
  const calendars = useApp((s) => s.calendars)
  const toggle = (c: Calendar) => void attempt(async () => (await api.setCalendar(c.id, c.name, c.color, !c.enabled), await reloadCalendars()))
  return (
    <nav aria-label="Calendars" className="flex w-56 shrink-0 flex-col gap-0.5 overflow-y-auto border-r border-border bg-panel-2 px-2 py-3">
      <h2 className="px-2.5 pb-1 text-[11px] font-semibold uppercase tracking-wide text-text-3">Calendars</h2>
      {calendars.map((c) => (
        <label key={c.id} className="flex h-8 shrink-0 items-center gap-2.5 rounded-lg px-2.5 hover:bg-hover">
          <input type="checkbox" checked={c.enabled} onChange={() => toggle(c)} style={{ accentColor: colorOf(c) }} />
          <span className="min-w-0 flex-1 truncate" title={c.name}>{c.name}</span>
          {c.error && <TriangleAlert className="size-3.5 shrink-0 text-danger" aria-label={c.error}><title>{c.error}</title></TriangleAlert>}
        </label>
      ))}
      {!calendars.length && <p className="px-2.5 py-1 text-[12px] text-text-3">No calendars yet.</p>}
      <Btn variant="ghost" size="sm" className="mt-2 justify-start" onClick={() => set({ panel: 'settings', settingsTab: 'calendars' })}>
        <Plus className="size-3.5" /> Add a calendar
      </Btn>
    </nav>
  )
}

const REPEATS = [['', 'Does not repeat'], ['DAILY', 'Every day'], ['WEEKLY', 'Every week'], ['MONTHLY', 'Every month'], ['YEARLY', 'Every year']]
const ALARMS: [number | null, string][] = [[null, 'None'], [0, 'When it starts'], [10, '10 minutes before'], [30, '30 minutes before'], [60, '1 hour before'], [1440, '1 day before']]

function EventEditor({ event, onClose }: { event: Occurrence; onClose: () => void }) {
  const calendars = useApp((s) => s.calendars)
  const writable = calendars.filter((c) => !c.readonly)
  const existing = event.event !== 0
  const [form, setForm] = useState(() => {
    const [first, after] = days(event)
    return {
      calendar: event.calendar || writable[0]?.id || 0,
      summary: event.summary,
      location: event.location,
      description: event.description,
      all_day: event.all_day,
      start: timeValue(event.start),
      end: timeValue(event.end),
      from: dateValue(first),
      to: dateValue(addDays(after, -1)),
      repeat: event.repeat.match(/^FREQ=(DAILY|WEEKLY|MONTHLY|YEARLY)$/)?.[1] ?? event.repeat,
      attendees: event.attendees.join(', '),
      alarm: event.alarm,
    }
  })
  const [busy, setBusy] = useState(false)
  const [asking, setAsking] = useState(false)
  const update = (part: Partial<typeof form>) => setForm((f) => ({ ...f, ...part }))
  const readonly = event.readonly

  const run = (work: () => Promise<unknown>) => {
    setBusy(true)
    void attempt(async () => {
      await work()
      await reloadCalendars()
      onClose()
    }).finally(() => setBusy(false))
  }
  const save = () => {
    const start = form.all_day ? utcMidnight(form.from) : seconds(new Date(form.start))
    const end = form.all_day ? utcMidnight(form.to < form.from ? form.from : form.to) + 86_400 : seconds(new Date(form.end))
    const input: EventInput = {
      calendar: form.calendar, event: existing ? event.event : null, original: event.original, summary: form.summary, location: form.location,
      description: form.description, start, end: Math.max(end, start), all_day: form.all_day, repeat: form.repeat,
      attendees: form.attendees.split(/[,;\s]+/).filter(Boolean), alarm: form.alarm,
    }
    run(() => api.saveEvent(input))
  }
  const remove = (only: boolean) => run(() => api.deleteEvent(event.event, only ? event.original : null))

  return (
    <Modal
      open
      onOpenChange={(o) => !o && onClose()}
      title={readonly ? event.summary : existing ? 'Edit event' : 'New event'}
      description={event.repeat && !readonly ? 'Changes apply to every event in the series.' : undefined}
      footer={
        readonly ? (
          <Btn onClick={onClose}>Close</Btn>
        ) : asking ? (
          <>
            <span className="mr-auto text-text-2">Delete which?</span>
            <Btn onClick={() => remove(true)} disabled={busy}>This event</Btn>
            <Btn variant="danger" onClick={() => remove(false)} disabled={busy}>All events</Btn>
          </>
        ) : (
          <>
            {existing && <Btn variant="ghost" className="mr-auto text-danger" disabled={busy} onClick={() => (event.repeat ? setAsking(true) : remove(false))}>Delete</Btn>}
            <Btn onClick={onClose}>Cancel</Btn>
            <Btn variant="primary" onClick={save} disabled={busy || !form.calendar || !form.summary.trim()}>Save</Btn>
          </>
        )
      }
    >
      {!writable.length && !readonly && <p className="mb-3 text-text-2">Add a calendar first: Settings, Calendars.</p>}
      <fieldset disabled={readonly} className="space-y-3">
        <input autoFocus aria-label="Title" placeholder="Title" value={form.summary} onChange={(e) => update({ summary: e.target.value })} className={inputCls} />
        {!readonly && (
          <Field label="Calendar">
            <select value={form.calendar} disabled={existing} onChange={(e) => update({ calendar: Number(e.target.value) })} className={inputCls}>
              {writable.map((c) => <option key={c.id} value={c.id}>{c.name}</option>)}
            </select>
          </Field>
        )}
        <label className="flex items-center gap-2"><input type="checkbox" checked={form.all_day} onChange={(e) => update({ all_day: e.target.checked })} /> All day</label>
        <div className="grid grid-cols-2 gap-3">
          {form.all_day ? (
            <>
              <Field label="From"><input type="date" value={form.from} onChange={(e) => update({ from: e.target.value })} className={inputCls} /></Field>
              <Field label="Through"><input type="date" value={form.to} min={form.from} onChange={(e) => update({ to: e.target.value })} className={inputCls} /></Field>
            </>
          ) : (
            <>
              <Field label="Starts">
                <input
                  type="datetime-local"
                  value={form.start}
                  className={inputCls}
                  // Moving the start keeps the length.
                  onChange={(e) => {
                    const length = new Date(form.end).getTime() - new Date(form.start).getTime()
                    const start = e.target.value
                    update({ start, end: start && length > 0 ? timeValue((new Date(start).getTime() + length) / 1000) : form.end })
                  }}
                />
              </Field>
              <Field label="Ends"><input type="datetime-local" value={form.end} min={form.start} onChange={(e) => update({ end: e.target.value })} className={inputCls} /></Field>
            </>
          )}
        </div>
        <div className="grid grid-cols-2 gap-3">
          <Field label="Repeats">
            <select value={form.repeat} onChange={(e) => update({ repeat: e.target.value })} className={inputCls}>
              {REPEATS.map(([v, l]) => <option key={v} value={v}>{l}</option>)}
              {!REPEATS.some(([v]) => v === form.repeat) && <option value={form.repeat}>Custom</option>}
            </select>
          </Field>
          <Field label="Reminder">
            <select value={String(form.alarm)} onChange={(e) => update({ alarm: e.target.value === 'null' ? null : Number(e.target.value) })} className={inputCls}>
              {ALARMS.map(([v, l]) => <option key={l} value={String(v)}>{l}</option>)}
              {!ALARMS.some(([v]) => v === form.alarm) && <option value={String(form.alarm)}>{form.alarm} minutes before</option>}
            </select>
          </Field>
        </div>
        <Field label="Location"><input value={form.location} onChange={(e) => update({ location: e.target.value })} className={inputCls} /></Field>
        <Field label="Guests" hint="Email addresses, separated by commas"><input value={form.attendees} onChange={(e) => update({ attendees: e.target.value })} className={inputCls} /></Field>
        <Field label="Notes"><textarea rows={3} value={form.description} onChange={(e) => update({ description: e.target.value })} className={cx(inputCls, 'h-auto py-1.5')} /></Field>
      </fieldset>
    </Modal>
  )
}

function Chip({ event, onOpen }: { event: Occurrence; onOpen: (e: Occurrence) => void }) {
  return (
    <button
      onClick={(e) => (e.stopPropagation(), onOpen(event))}
      className="flex w-full min-w-0 items-center gap-1.5 rounded px-1 text-left text-[11.5px] leading-5 hover:bg-hover"
      style={event.all_day ? { background: `color-mix(in oklab, ${colorOf(event)} 22%, transparent)` } : undefined}
    >
      {!event.all_day && <span className="size-1.5 shrink-0 rounded-full" style={{ background: colorOf(event) }} />}
      {!event.all_day && <span className="shrink-0 text-text-3">{clock(event.start)}</span>}
      <span className="truncate">{event.summary || '(no title)'}</span>
    </button>
  )
}

function Month({ anchor, events, onOpen, onDayOpen }: { anchor: Date; events: Occurrence[]; onOpen: (e: Occurrence) => void; onDayOpen: (d: Date) => void }) {
  const grid = monthGrid(anchor)
  const today = dateValue(new Date())
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="grid grid-cols-7 border-b border-border text-[11px] font-semibold uppercase tracking-wide text-text-3">
        {grid.slice(0, 7).map((d) => <div key={d.getDay()} className="px-2 py-1">{d.toLocaleDateString(undefined, { weekday: 'short' })}</div>)}
      </div>
      <div className="grid min-h-0 flex-1 grid-cols-7 grid-rows-6">
        {grid.map((day) => {
          const here = events.filter((e) => onDay(e, day))
          return (
            <div key={dateValue(day)} onClick={() => onOpen(blank(day))} className={cx('min-h-0 overflow-hidden border-b border-r border-border p-1', day.getMonth() !== anchor.getMonth() && 'bg-panel-2 text-text-3')}>
              <button aria-label={day.toDateString()} onClick={(e) => (e.stopPropagation(), onDayOpen(day))} className={cx('mb-0.5 flex size-5 items-center justify-center rounded-full text-[11.5px] hover:bg-hover', dateValue(day) === today && 'bg-accent font-semibold text-accent-fg hover:bg-accent')}>
                {day.getDate()}
              </button>
              {here.slice(0, 3).map((e) => <Chip key={`${e.event}-${e.start}`} event={e} onOpen={onOpen} />)}
              {here.length > 3 && <button className="px-1 text-[11px] text-text-3" onClick={(e) => (e.stopPropagation(), onDayOpen(day))}>{here.length - 3} more</button>}
            </div>
          )
        })}
      </div>
    </div>
  )
}

function Hours({ shown, events, onOpen }: { shown: Date[]; events: Occurrence[]; onOpen: (e: Occurrence) => void }) {
  const scroller = useRef<HTMLDivElement>(null)
  const today = dateValue(new Date())
  const columns = { gridTemplateColumns: `56px repeat(${shown.length}, minmax(0, 1fr))` }
  useEffect(() => {
    scroller.current!.scrollTop = 7 * HOUR
  }, [])
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="grid border-b border-border pr-2" style={columns}>
        <div />
        {shown.map((d) => (
          <div key={dateValue(d)} className="min-w-0 border-l border-border p-1">
            <div className={cx('px-1 text-[12px] font-semibold', dateValue(d) === today && 'text-accent-ink')}>{d.toLocaleDateString(undefined, { weekday: 'short', day: 'numeric' })}</div>
            {events.filter((e) => e.all_day && onDay(e, d)).map((e) => <Chip key={`${e.event}-${e.start}`} event={e} onOpen={onOpen} />)}
          </div>
        ))}
      </div>
      <div ref={scroller} className="min-h-0 flex-1 overflow-y-auto">
        <div className="grid" style={{ ...columns, height: 24 * HOUR }}>
          <div>
            {Array.from({ length: 24 }, (_, h) => (
              <div key={h} className="pr-2 text-right text-[11px] text-text-3" style={{ height: HOUR }}>{h ? hourLabel(h) : ''}</div>
            ))}
          </div>
          {shown.map((d) => (
            <div
              key={dateValue(d)}
              className="relative border-l border-border"
              style={{ backgroundImage: `repeating-linear-gradient(var(--border) 0 1px, transparent 1px ${HOUR}px)` }}
              onClick={(e) => onOpen(blank(d, Math.floor((e.clientY - e.currentTarget.getBoundingClientRect().top) / HOUR)))}
            >
              {place(events, d).map((p) => (
                <button
                  key={`${p.event.event}-${p.event.start}`}
                  onClick={(e) => (e.stopPropagation(), onOpen(p.event))}
                  className="absolute overflow-hidden rounded-md border-l-[3px] px-1.5 text-left text-[11.5px] leading-4"
                  style={{
                    top: (p.top / 60) * HOUR, height: (p.height / 60) * HOUR - 1, left: `${(p.column / p.columns) * 100}%`, width: `calc(${100 / p.columns}% - 2px)`,
                    borderColor: colorOf(p.event), background: `color-mix(in oklab, ${colorOf(p.event)} 18%, var(--panel))`,
                  }}
                >
                  <div className="truncate font-semibold">{p.event.summary || '(no title)'}</div>
                  <div className="truncate text-text-2">{clock(p.event.start)} {p.event.location}</div>
                </button>
              ))}
            </div>
          ))}
        </div>
      </div>
    </div>
  )
}

function Agenda({ from, events, onOpen }: { from: Date; events: Occurrence[]; onOpen: (e: Occurrence) => void }) {
  const list = Array.from({ length: 60 }, (_, i) => addDays(from, i))
    .map((day) => ({ day, here: events.filter((e) => onDay(e, day)) }))
    .filter((d) => d.here.length)
  return (
    <div className="min-h-0 flex-1 overflow-y-auto px-6 py-3">
      {!list.length && <p className="pt-20 text-center text-text-3">Nothing planned in the next 60 days.</p>}
      {list.map(({ day, here }) => (
        <div key={dateValue(day)} className="flex gap-4 border-b border-border py-2">
          <div className="w-32 shrink-0 font-semibold">{day.toLocaleDateString(undefined, { weekday: 'short', month: 'short', day: 'numeric' })}</div>
          <div className="min-w-0 flex-1">
            {here.map((e) => <Chip key={`${e.event}-${e.start}`} event={e} onOpen={onOpen} />)}
          </div>
        </div>
      ))}
    </div>
  )
}

export function CalendarView() {
  const version = useApp((s) => s.calendarVersion)
  const [span, setSpan] = useState<Span>('month')
  const [anchor, setAnchor] = useState(() => dayStart(new Date()))
  const [events, setEvents] = useState<Occurrence[]>([])
  const [editing, setEditing] = useState<Occurrence | null>(null)

  const shown = span === 'week' ? weekOf(anchor) : span === 'day' ? [anchor] : span === 'month' ? monthGrid(anchor) : [anchor, addDays(anchor, 59)]
  const from = seconds(shown[0]!) - 86_400
  const to = seconds(addDays(shown[shown.length - 1]!, 2))
  useEffect(() => {
    let current = true
    void attempt(async () => {
      const found = await api.occurrences(from, to)
      if (current) setEvents(found)
    })
    return () => {
      current = false
    }
  }, [from, to, version])

  const step = (n: number) => setAnchor(span === 'month' ? new Date(anchor.getFullYear(), anchor.getMonth() + n, 1) : addDays(anchor, n * (span === 'week' ? 7 : span === 'day' ? 1 : 30)))
  const title =
    span === 'day'
      ? anchor.toLocaleDateString(undefined, { dateStyle: 'full' })
      : anchor.toLocaleDateString(undefined, { month: 'long', year: 'numeric' })

  return (
    <section aria-label="Calendar" className="flex min-w-0 flex-1 flex-col bg-panel">
      <div className="flex shrink-0 items-center gap-2 border-b border-border px-3 py-1.5">
        <Btn size="sm" onClick={() => setAnchor(dayStart(new Date()))}>Today</Btn>
        <IconBtn label="Earlier" onClick={() => step(-1)}><ChevronLeft className="size-4" /></IconBtn>
        <IconBtn label="Later" onClick={() => step(1)}><ChevronRight className="size-4" /></IconBtn>
        <h1 className="flex-1 truncate text-[15px] font-semibold">{title}</h1>
        <IconBtn label="Sync calendars" onClick={() => void attempt(async () => (await api.syncCalendars(), await reloadCalendars()))}><RefreshCw className="size-4" /></IconBtn>
        <Segmented label="View" value={span} onChange={setSpan} options={[{ value: 'month', label: 'Month' }, { value: 'week', label: 'Week' }, { value: 'day', label: 'Day' }, { value: 'agenda', label: 'Agenda' }]} />
        <Btn size="sm" variant="primary" onClick={() => setEditing(blank(anchor))}><Plus className="size-3.5" /> New event</Btn>
      </div>
      {span === 'month' ? (
        <Month anchor={anchor} events={events} onOpen={setEditing} onDayOpen={(d) => (setAnchor(d), setSpan('day'))} />
      ) : span === 'agenda' ? (
        <Agenda from={anchor} events={events} onOpen={setEditing} />
      ) : (
        <Hours key={span} shown={shown} events={events} onOpen={setEditing} />
      )}
      {editing && <EventEditor event={editing} onClose={() => setEditing(null)} />}
    </section>
  )
}
