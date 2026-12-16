/** Keeps one checked copy of the in-app embedding model beside the perf data, for the
 * semantic-search scenario. Runs on the host: the measurement unit has no network.
 *
 * The repository and the pinned digests are read from the app's own manifest
 * (`DEFAULT_STATIC_MODEL_FILES` in vault-core's `ai/embedding_static.rs`), so a model change in
 * the app changes what is fetched here. A copy that no longer matches is fetched again; a fetch
 * that does not match is never put in place. Prints the folder that holds the files.
 */
import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { createReadStream, createWriteStream, existsSync } from 'node:fs'
import { mkdir, mkdtemp, readFile, rename, rm } from 'node:fs/promises'
import { join } from 'node:path'
import { Readable } from 'node:stream'
import { pipeline } from 'node:stream/promises'

const [cache] = process.argv.slice(2)
assert.ok(cache, 'usage: node perf/model.mjs <cache folder>')
const source = await readFile(
  'src-tauri/crates/vault-core/src/ai/embedding_static.rs',
  'utf8',
)
const repo = source.match(
  /pub const DEFAULT_STATIC_MODEL_REPO: &str = "([^"]+)";/,
)?.[1]
const block = source.match(
  /pub const DEFAULT_STATIC_MODEL_FILES: &\[ModelFile\] = &\[([\s\S]*?)\n\];/,
)?.[1]
assert.ok(repo && block, 'the app’s model manifest moved')
const files = [
  ...block.matchAll(
    /name: "([^"]+)",\s*sha256: "([0-9a-f]{64})",\s*repo: DEFAULT_STATIC_MODEL_REPO,/g,
  ),
].map(([, name, sha256]) => ({ name, sha256 }))
assert.equal(files.length, 3, 'the app’s model manifest changed shape')

// The app keeps one folder per repository, named as `filesystem_safe_path_segment` does.
const segment = [...Buffer.from(repo)]
  .map((byte) =>
    /[A-Za-z0-9._-]/.test(String.fromCharCode(byte))
      ? String.fromCharCode(byte)
      : '%' + byte.toString(16).toUpperCase().padStart(2, '0'),
  )
  .join('')
assert.ok(!segment.endsWith('.'), 'a repository name the app shortens')
const folder = join(cache, segment)

async function digest(file) {
  const hash = createHash('sha256')
  await pipeline(createReadStream(file), hash)
  return hash.digest('hex')
}

async function matches(dir) {
  for (const { name, sha256 } of files)
    if (
      !existsSync(join(dir, name)) ||
      (await digest(join(dir, name))) !== sha256
    )
      return false
  return true
}

if (!(await matches(folder))) {
  await mkdir(cache, { recursive: true })
  const staging = await mkdtemp(join(cache, 'fetching-'))
  try {
    for (const { name, sha256 } of files) {
      // The address the app downloads from (`ModelSource::Hub`).
      const response = await fetch(
        'https://huggingface.co/' + repo + '/resolve/main/' + name,
      )
      assert.ok(response.ok, name + ': HTTP ' + response.status)
      await pipeline(
        Readable.fromWeb(response.body),
        createWriteStream(join(staging, name)),
      )
      assert.equal(await digest(join(staging, name)), sha256, name)
    }
    await rm(folder, { recursive: true, force: true })
    await rename(staging, folder)
  } finally {
    await rm(staging, { recursive: true, force: true })
  }
}
process.stdout.write(folder + '\n')
