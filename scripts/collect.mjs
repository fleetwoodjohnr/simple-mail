// Copies the installers into <out> under predictable names without spaces:
//   Simple-Mail_<version>_<build>.<ext>
//   node scripts/collect.mjs <target release dir> <out> <build> <bundles>
// Fails if one of the requested bundles is missing. The macOS app archive is made by the workflow.
import { copyFileSync, mkdirSync, readFileSync, readdirSync } from 'node:fs'
import path from 'node:path'

const [release, out, build, bundles] = process.argv.slice(2)
const { version } = JSON.parse(readFileSync('package.json', 'utf8'))
const kinds = { appimage: ['.AppImage', '.AppImage'], deb: ['.deb', '.deb'], rpm: ['.rpm', '.rpm'], nsis: ['.exe', '-setup.exe'], msi: ['.msi', '.msi'], dmg: ['.dmg', '.dmg'] }

mkdirSync(out, { recursive: true })
for (const bundle of bundles.split(',').filter((b) => b !== 'app')) {
  const [found_as, saved_as] = kinds[bundle]
  const dir = path.join(release, 'bundle', bundle)
  const found = readdirSync(dir).filter((f) => f.endsWith(found_as))
  if (found.length !== 1) throw new Error(`expected one ${found_as} in ${dir}, found ${found.length}`)
  copyFileSync(path.join(dir, found[0]), path.join(out, `Simple-Mail_${version}_${build}${saved_as}`))
}
