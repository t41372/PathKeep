/**
 * Antigravity's folders under a fake home, written from the agent-history
 * library's own test fixtures
 * (src-tauri/crates/agent-history/tests/fixtures/antigravity/): Antigravity
 * keeps each conversation's body as a SQLite database of protobuf steps, so
 * the SQL there, with the steps as hex blobs, is the format itself.
 *
 * The CLI's folder (`.gemini/antigravity-cli`) holds a conversation, its
 * subagent, the tool's catalogue, an annotation that titles the
 * conversation, and a picture the first step points to. The IDE's migration
 * copy (`.gemini/antigravity-backup`) holds one older conversation whose
 * body the tool encrypted. Dates are the fixtures' (January 2026).
 *
 * Responsibilities: the files and the facts a spec needs to find them.
 * Not responsible for: what PathKeep reads from them, or the other tools'
 * folders (generate.mjs).
 */
import { DatabaseSync } from 'node:sqlite'
import { mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const FIXTURES = fileURLToPath(
  new URL(
    '../../../src-tauri/crates/agent-history/tests/fixtures/antigravity/',
    import.meta.url,
  ),
)

/** A 1×1 PNG, so the attachment is a picture a viewer can open. */
const PICTURE = Buffer.from(
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==',
  'base64',
)

/** What the fixtures hold, as a spec looks for it. */
export const ANTIGRAVITY = {
  main: '10000000-0000-4000-8000-000000000001',
  child: '10000000-0000-4000-8000-000000000002',
  encrypted: '10000000-0000-4000-8000-000000000003',
  /** The annotation's title, which wins over the catalogue's. */
  mainTitle: 'Orchard atlas',
  /** The catalogue's title for the encrypted conversation. */
  encryptedTitle: 'Previous survey',
  prompt: 'Map the orchard.',
  reply: 'Here is the map.',
  /**
   * The tool call the reply makes, in the reply's step, and the result it
   * gets, in the next step (`coordinator.sql`).
   */
  callId: 'call-map',
  callName: 'view_file',
  result: 'Synthetic map legend',
}

function database(file, ...scripts) {
  mkdirSync(path.dirname(file), { recursive: true })
  const db = new DatabaseSync(file)
  try {
    for (const script of scripts)
      db.exec(readFileSync(path.join(FIXTURES, script), 'utf8'))
  } finally {
    db.close()
  }
}

function write(root, relative, data) {
  const file = path.join(root, relative)
  mkdirSync(path.dirname(file), { recursive: true })
  writeFileSync(file, data)
}

/** Writes Antigravity's two folders under `home` and returns them. */
export function writeAntigravity(home) {
  const cli = path.join(home, '.gemini', 'antigravity-cli')
  const ide = path.join(home, '.gemini', 'antigravity-backup')
  const { main, child, encrypted } = ANTIGRAVITY
  database(
    path.join(cli, 'conversations', `${main}.db`),
    'body.sql',
    'coordinator.sql',
  )
  database(
    path.join(cli, 'conversations', `${child}.db`),
    'body.sql',
    'worker.sql',
  )
  database(path.join(cli, 'conversation_summaries.db'), 'catalogue.sql')
  write(cli, `annotations/${main}.pbtxt`, 'title: "Orchard atlas"\n')
  write(cli, `brain/${main}/map.png`, PICTURE)
  // Bytes no protobuf reader can open: what an encrypted body looks like.
  write(
    ide,
    `conversations/${encrypted}.pb`,
    Buffer.from(Array.from({ length: 512 }, (_, i) => (i * 151 + 7) % 256)),
  )
  return { cli, ide }
}

/** Deletes Antigravity's folders, as uninstalling it with its data would. */
export function removeAntigravity(home) {
  rmSync(path.join(home, '.gemini'), { recursive: true, force: true })
}
