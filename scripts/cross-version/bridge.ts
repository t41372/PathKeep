/**
 * Calls one PathKeep version's dev bridge for the cross-version check, and
 * keeps every reply under CROSS_VERSION_OUT/replies, whatever it is.
 *
 * Responsibilities: the bridge's address, waiting for it, the calls the specs
 * share (a new backed-up archive, the archive's visit total).
 * Not responsible for: what a spec expects of the replies.
 *
 * It runs in this checkout and in the released versions' checkouts, so it uses
 * only commands and arguments v0.4.0 already had.
 */
import { mkdirSync, writeFileSync } from 'node:fs'
import path from 'node:path'
import { expect, type APIRequestContext } from '@playwright/test'

export function required(name: string): string {
  const value = process.env[name]
  if (!value) throw new Error(`${name} is not set; run.sh sets it`)
  return value
}

const bridge = `http://127.0.0.1:${required('PATHKEEP_DEV_IPC_PORT')}`
/** The run's folder for this version: replies, and any file a spec makes. */
export const out = path.resolve(required('CROSS_VERSION_OUT'))
const replies = path.join(out, 'replies')

export async function bridgeUp(request: APIRequestContext) {
  mkdirSync(replies, { recursive: true })
  await expect
    .poll(
      async () => {
        try {
          return (await request.get(`${bridge}/health`)).ok()
        } catch {
          return false
        }
      },
      { timeout: 600_000, intervals: [2_000, 5_000] },
    )
    .toBe(true)
}

/** Calls a command and keeps the reply, an error as much as a success. */
export async function attempt(
  request: APIRequestContext,
  command: string,
  payload: unknown = {},
  name = command,
) {
  const response = await request.post(`${bridge}/commands/${command}`, {
    data: payload,
    timeout: 900_000,
  })
  const text = await response.text()
  let reply: unknown = text
  try {
    reply = JSON.parse(text)
  } catch {
    // Kept as text.
  }
  writeFileSync(
    path.join(replies, `${name}.json`),
    JSON.stringify(
      { command, payload, status: response.status(), reply },
      null,
      2,
    ),
  )
  return { status: response.status(), text }
}

/** Calls a command, keeps the reply, and fails on an error. */
export async function call<T>(
  request: APIRequestContext,
  command: string,
  payload: unknown = {},
  name = command,
): Promise<T> {
  const { status, text } = await attempt(request, command, payload, name)
  if (status < 200 || status >= 300)
    throw new Error(`${command}: ${status} ${text}`)
  return JSON.parse(text) as T
}

/** Every visit the archive holds, as History counts them. */
export async function visitTotal(request: APIRequestContext, name: string) {
  const page = await call<{ total: number; totalExact?: boolean }>(
    request,
    'query_history',
    { query: { limit: 1, includeTotal: true } },
    name,
  )
  expect(page.totalExact ?? true, 'History counted every visit').toBe(true)
  return page.total
}

/**
 * A new archive over the two synthetic Chrome profiles, backed up once.
 * Returns its visit total.
 */
export async function backedUpArchive(
  request: APIRequestContext,
  mode: 'Plaintext' | 'Encrypted',
  password: string | null,
) {
  const snapshot = await call<{ config: Record<string, unknown> }>(
    request,
    'app_snapshot',
    {},
    'app_snapshot-before',
  )
  await call(request, 'initialize_archive', {
    config: {
      ...snapshot.config,
      archiveMode: mode,
      selectedProfileIds: ['chrome:Default', 'chrome:Profile 1'],
    },
    databaseKey: password,
  })
  await call(request, 'run_backup_now', { dueOnly: false })
  const total = await visitTotal(request, 'query_history-total-backed-up')
  expect(total, 'the backup found the synthetic visits').toBeGreaterThan(0)
  return total
}
