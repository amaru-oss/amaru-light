// Builds the plugin: index.ts and plugin.json become one .wasm file in dist/.
import { execFileSync } from 'node:child_process'
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { build } from 'esbuild'

const manifest = readFileSync('plugin.json')
const { id, version } = JSON.parse(manifest)
// A plugin outside of this repository has its own copy of plugin/wit.
const wit = existsSync('wit') ? 'wit' : '../../../plugin/wit'
const file = `dist/${id}-${version}.wasm`

/** A number as WebAssembly writes the length of a section (LEB128). */
function size(n) {
  const bytes = []
  do {
    bytes.push((n & 0x7f) | (n > 0x7f ? 0x80 : 0))
    n >>>= 7
  } while (n)
  return Buffer.from(bytes)
}

mkdirSync('dist', { recursive: true })
await build({
  entryPoints: ['index.ts'],
  outfile: 'dist/index.js',
  bundle: true,
  format: 'esm',
  target: 'es2023',
  external: ['amaru:*'],
})
const flags = ['--sync', '--opt-size', '--stub-wasi']
const args = ['--wit', wit, '--js', 'dist/index.js', '--output', file, ...flags]
execFileSync('npx', ['componentize-qjs', ...args], { stdio: 'inherit' })

// The manifest goes into the file, so that one digest covers both.
const name = Buffer.from('amaru:manifest')
const section = Buffer.concat([size(name.length), name, manifest])
writeFileSync(
  file,
  Buffer.concat([readFileSync(file), Buffer.from([0]), size(section.length), section]),
)
console.log(file)
