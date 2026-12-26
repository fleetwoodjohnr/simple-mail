// Fails unless the tag matches package.json, Cargo.toml and the Tauri config, and the rpm has its epoch.
import { readFileSync } from 'node:fs'

const json = (path) => JSON.parse(readFileSync(path, 'utf8')).version
const versions = {
  'package.json': json('package.json'),
  'Cargo.toml': readFileSync('Cargo.toml', 'utf8').match(/^version = "([^"]+)"/m)?.[1],
  'src-tauri/tauri.conf.json': json('src-tauri/tauri.conf.json'),
}
const tag = process.env.RELEASE_TAG || `v${versions['package.json']}`
if (!/^v\d+\.\d+\.\d+$/.test(tag)) throw new Error(`${tag} isn't vMAJOR.MINOR.PATCH`)
const wrong = Object.entries(versions).filter(([, v]) => `v${v}` !== tag)
if (wrong.length) throw new Error(`${tag} doesn't match ${wrong.map(([f, v]) => `${f} (${v})`).join(', ')}`)
// Fedora has an unrelated simple-mail 3.x (a Qt library). Without an epoch dnf takes it for a newer
// version and replaces the app with it. An epoch must never go down: updates would stop.
const { epoch } = JSON.parse(readFileSync('src-tauri/tauri.conf.json', 'utf8')).bundle.linux.rpm
if (!(epoch >= 1)) throw new Error(`the rpm epoch must be at least 1, not ${epoch}`)
console.log(`Versions match ${tag}`)
