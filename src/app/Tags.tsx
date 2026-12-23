import { Check, Plus, X } from 'lucide-react'
import type { ComponentType, ReactNode } from 'react'
import { act } from './actions'
import { set, useApp } from './store'

const Dot = ({ color }: { color?: string }) => <span aria-hidden className="size-2 shrink-0 rounded-full" style={{ background: color }} />

export function TagChip({ name, onRemove }: { name: string; onRemove?: () => void }) {
  const color = useApp((s) => s.tags.find((t) => t.name === name)?.color)
  return (
    <span className="inline-flex max-w-32 shrink-0 items-center gap-1 rounded-full border border-border bg-panel-2 px-1.5 text-[11px] leading-[17px] text-text-2">
      <Dot color={color} />
      <span className="truncate">{name}</span>
      {onRemove && (
        <button type="button" aria-label={`Remove tag ${name}`} onClick={onRemove} className="rounded-full hover:text-danger">
          <X className="size-3" />
        </button>
      )}
    </span>
  )
}

/** The entries of a "Tag" menu: what the conversations have is ticked, choosing it takes it off. */
export function TagItems({ ids, has, Item }: { ids: () => number[]; has: (tag: string) => boolean; Item: ComponentType<{ icon?: ReactNode; onSelect: () => void; children: ReactNode }> }) {
  const tags = useApp((s) => s.tags)
  return (
    <>
      {tags.map((t) => (
        <Item key={t.name} icon={has(t.name) ? <Check className="size-3.5" /> : <span className="mx-[3px]"><Dot color={t.color} /></span>} onSelect={() => void act({ kind: has(t.name) ? 'untag' : 'tag', tag: t.name }, ids())}>
          {t.name}
        </Item>
      ))}
      <Item icon={<Plus className="size-3.5" />} onSelect={() => set({ dialog: { kind: 'new-tag', ids: ids() } })}>New tag…</Item>
    </>
  )
}
