// Writes index.json, the list of the plugins in a marketplace. Run it in the
// root of the marketplace's repository after you add or replace a plugin:
//
//   node marketplace.mjs
//
// It needs Node.js 22 or later and nothing else.
import { createHash } from 'node:crypto'
import { globSync, readFileSync, writeFileSync } from 'node:fs'
import { sep } from 'node:path'

/** The number at `at`, and where it ends (LEB128). */
function number(bytes, at) {
  let value = 0
  for (let shift = 0; ; shift += 7) {
    const byte = bytes[at++]
    if (byte === undefined) throw new Error('it is cut off')
    value += (byte & 0x7f) * 2 ** shift
    if (byte < 0x80) return [value, at]
  }
}

/** The manifest in the bytes of a plugin file. */
function manifest(bytes) {
  // After a header of 8 bytes come sections: a kind, a length and the content.
  for (let at = 8; at < bytes.length;) {
    const kind = bytes[at]
    const [length, start] = number(bytes, at + 1)
    at = start + length
    if (kind !== 0) continue
    // A section of kind 0 starts with its name.
    const [size, name] = number(bytes, start)
    if (bytes.toString('utf8', name, name + size) === 'amaru:manifest')
      return JSON.parse(bytes.toString('utf8', name + size, at))
  }
  throw new Error('it is no Amaru plugin')
}

/** What the index says about the plugin in `file`. */
function offer(file) {
  const bytes = readFileSync(file)
  const digest = `sha256:${createHash('sha256').update(bytes).digest('hex')}`
  try {
    return { file: file.split(sep).join('/'), digest, manifest: manifest(bytes) }
  } catch (e) {
    throw new Error(`${file}: ${e.message}`, { cause: e })
  }
}

const files = globSync('**/*.wasm', { exclude: (name) => /(^|[\\/])node_modules$/.test(name) })
const plugins = files.sort().map(offer)
const seen = new Map()
for (const { file, manifest } of plugins) {
  const other = seen.get(manifest.id)
  if (other) throw new Error(`${other} and ${file} are both ${manifest.id}: keep one version`)
  seen.set(manifest.id, file)
}
writeFileSync('index.json', `${JSON.stringify({ plugins }, null, 2)}\n`)
console.log(`index.json lists ${plugins.length} plugin(s)`)
