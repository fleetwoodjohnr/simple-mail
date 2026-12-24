import { readFileSync } from 'node:fs'
import { describe, expect, it } from 'vitest'
import { ACCENTS } from './accents'

const lum = (hex: string) => {
  const [r, g, b] = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255).map((c) => (c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4))
  return 0.2126 * r + 0.7152 * g + 0.0722 * b
}
const ratio = (a: string, b: string) => {
  const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p)
  return (x + 0.05) / (y + 0.05)
}

describe('accent colours', () => {
  for (const a of ACCENTS) {
    it(`${a.label}: white text is readable and it stands out on every surface`, () => {
      expect(ratio('#ffffff', a.color)).toBeGreaterThanOrEqual(4.5)
      for (const surface of ['#141a22', '#181f29', '#1d2530', '#1f2833']) expect(ratio(a.color, surface)).toBeGreaterThanOrEqual(3)
      for (const surface of ['#f4f6f9', '#ffffff']) expect(ratio(a.color, surface)).toBeGreaterThanOrEqual(3)
    })
  }
})

it('text is readable on every surface', () => {
  const css = readFileSync('src/styles.css', 'utf8')
  for (const theme of [':root {', '.dark {']) {
    const block = css.slice(css.indexOf(`\n${theme}`), css.indexOf('}', css.indexOf(`\n${theme}`)))
    const color = (name: string) => block.match(new RegExp(`--${name}: (#[0-9a-f]{6})`))![1]!
    for (const text of ['text', 'text-2', 'text-3', 'danger'])
      for (const surface of ['bg', 'panel', 'panel-2', 'elev', 'workspace']) expect(ratio(color(text), color(surface)), `${theme} ${text} on ${surface}`).toBeGreaterThanOrEqual(4.5)
  }
})
