/**
 * Opening a data folder a development build of 0.6 made
 * (tests/fixtures/v0.6-dev-archive). Its Agent conversations' read model
 * kept a copy of every record, which 0.6.0 drops; no 0.6 was released, so
 * the first open builds the read model again from the evidence instead of
 * migrating it.
 *
 * Proves:
 * - the open shows the update screen in place of the app, naming the
 *   rebuild of the conversations with how many of their files are done
 *   (held there by a test hold while the screen is read: the fixture
 *   rebuilds in about a second); the app reports the evidence's own update,
 *   then every file rebuilt and then put into the search index, in that
 *   order, counting up at least about once a second;
 * - the archive then opens with the new read model in place of the old
 *   file; every conversation is listed and the readable ones open with their
 *   records, on screen too; nothing the person set is lost: the star, the
 *   put-away one, the one in the trash, the renamed title, the renamed
 *   project in the section the person made, the Insights preferences;
 * - Records search finds what the person and the agents wrote;
 * - a second start opens it with no rebuild: the read model file is the
 *   same one.
 *
 * Runs after archive-refusal.spec, which ends at setup with the data folder
 * empty, so the running app finds this folder on its next launch check.
 */
import { execFileSync } from 'node:child_process'
import { readFileSync, statSync } from 'node:fs'
import path from 'node:path'
import { expect, test } from '@playwright/test'
import type { ArchiveUpgradeProgress } from '../../src/lib/types'
import {
  chatRow,
  openChat,
  openHistory,
  readerTitle,
  transcript,
  wireCounts,
  wireHeader,
  wireList,
  type WireChat,
} from './support/agent-chats'
import { wirePreferences } from './support/agent-insights'
import { wireProjectList } from './support/agent-projects'
import { wireSearch } from './support/agent-search'
import { killAndRestartApp } from './support/app'
import { dataRoot } from './support/archive-recovery'
import { recordBridgeEvents } from './support/bridge-events'
import { backend, injectFault } from './support/fixture'

const FIXTURE = path.resolve('tests/fixtures/v0.6-dev-archive')
const CHANNEL = 'pathkeep://archive-upgrade'
const CONVERSATION_PHASES = ['conversationRebuild', 'conversationSearch']

interface Expected {
  conversations: number
  readable: string[]
  starred: string
  putAway: string
  trashed: string
  renamed: { nativeId: string; title: string; word: string }
  project: { mainFolder: string; name: string; section: string }
  insightPreferences: Record<string, unknown>
  search: { nativeId: string; allowed: string[]; excluded: string[] }[]
}

const expected = JSON.parse(
  readFileSync(path.join(FIXTURE, 'expected.json'), 'utf8'),
) as Expected

const readModel = () =>
  path.join(dataRoot(), 'derived', 'agent-history-read-model.db')

/** A conversation's subagents, and theirs, all pages. */
async function subagents(id: string): Promise<WireChat[]> {
  const found: WireChat[] = []
  let after: string | null = null
  do {
    const page: { children: WireChat[]; childrenAfter: string | null } =
      await backend('list_agent_conversation_branches', {
        request: { id, ...(after ? { childrenAfter: after } : {}) },
      })
    found.push(...page.children)
    after = page.childrenAfter
  } while (after)
  for (const child of [...found])
    if (child.childCount > 0) found.push(...(await subagents(child.id)))
  return found
}

/**
 * Every saved conversation by its tool's ID: the put-away ones, the trash
 * and the subagents (listed under their conversation) included.
 */
async function everyConversation() {
  const byId = new Map<string, WireChat>()
  for (const flags of [[], ['archived'], ['trash']])
    for (const chat of await wireList({ flags })) {
      byId.set(chat.id, chat)
      if (chat.childCount > 0)
        for (const child of await subagents(chat.id)) byId.set(child.id, child)
    }
  const byNative = new Map<string, WireChat>()
  for (const chat of byId.values()) {
    const { nativeSessionId } = await wireHeader(chat.id)
    expect(nativeSessionId, chat.id).not.toBeNull()
    byNative.set(nativeSessionId!, chat)
  }
  // As many as the app counts.
  const counts = await wireCounts()
  expect(byNative.size).toBe(counts.savedRoots + counts.savedChildren)
  return byNative
}

async function zone() {
  return (await backend<{ shown: string }>('get_insights_time_zone', {})).shown
}

test.describe.configure({ mode: 'serial' })

test('a development archive opens with its conversations rebuilt and every choice kept', async ({
  page,
}) => {
  test.setTimeout(900_000)
  execFileSync('tar', [
    '-xzf',
    path.join(FIXTURE, 'data.tar.gz'),
    '-C',
    dataRoot(),
  ])
  const oldReadModel = statSync(readModel()).ino

  const events = await recordBridgeEvents<ArchiveUpgradeProgress>(CHANNEL)
  // The backend waits after its first count of the rebuild while this file
  // is there (debug builds only).
  const release = injectFault('reader-rebuild-hold')
  let released: number
  try {
    await page.goto('/')
    await expect(
      page.getByRole('heading', { name: 'Updating your archive' }),
    ).toBeVisible({ timeout: 300_000 })
    await expect(page.getByRole('status')).toHaveText(
      new RegExp('^Rebuilding the agent conversations · \\d+ of \\d+ files$'),
    )
  } finally {
    release()
    released = Date.now()
  }
  try {
    await expect(
      page.getByRole('navigation', { name: 'Main navigation' }),
    ).toBeVisible({ timeout: 600_000 })
  } finally {
    events.close()
  }

  // The app reported the evidence's own update, then both steps, each
  // counting its source files up to the end, and often enough for the bar
  // to move once it was let go.
  const steps = events.all.map((event, index) => ({
    ...event,
    at: events.at[index],
  }))
  const phases = steps.map((step) => step.phase)
  const firstRebuild = phases.indexOf('conversationRebuild')
  expect(firstRebuild).toBeGreaterThanOrEqual(0)
  // The fixture's evidence is three versions behind this build.
  expect(phases.indexOf('schemaMigration')).toBeGreaterThanOrEqual(0)
  expect(phases.lastIndexOf('schemaMigration')).toBeLessThan(firstRebuild)
  expect(phases.indexOf('conversationSearch')).toBeGreaterThan(
    phases.lastIndexOf('conversationRebuild'),
  )
  for (const phase of CONVERSATION_PHASES) {
    const step = steps.filter((event) => event.phase === phase)
    expect(step.length, phase).toBeGreaterThan(0)
    const total = step[0].total
    expect(total, phase).toBeGreaterThan(0)
    for (const event of step) expect(event.total, phase).toBe(total)
    expect(step.at(-1)!.processed, phase).toBe(total)
    for (let i = 1; i < step.length; i++) {
      expect(step[i].processed, phase).toBeGreaterThanOrEqual(
        step[i - 1].processed,
      )
      if (step[i - 1].at >= released)
        expect(step[i].at - step[i - 1].at, phase).toBeLessThan(2_000)
    }
  }
  // Then the end of the update, which takes the screen away.
  expect(steps.at(-1)!.done).toBe(true)

  // A new read model in place of the old file.
  expect(statSync(readModel()).ino).not.toBe(oldReadModel)

  // Every conversation, each mark the person set.
  const saved = await everyConversation()
  expect(saved.size).toBe(expected.conversations)
  for (const native of expected.readable) {
    const chat = saved.get(native)
    expect(chat, native).toBeDefined()
    expect((await wireHeader(chat!.id)).visibleRecords, native).toBeGreaterThan(
      0,
    )
  }
  expect(saved.get(expected.starred)?.starred).toBe(true)
  expect(saved.get(expected.putAway)?.archived).toBe(true)
  expect(saved.get(expected.trashed)?.trashed).toBe(true)
  const renamed = saved.get(expected.renamed.nativeId)!
  expect(renamed.title).toBe(expected.renamed.title)
  expect(renamed.titleSource).toBe('user')

  const projects = await wireProjectList()
  const project = projects.items.find(
    (item) => item.mainFolder === expected.project.mainFolder,
  )
  expect(project?.displayName).toBe(expected.project.name)
  const section = projects.arrangement.find(
    (node) => node.kind === 'section' && node.name === expected.project.section,
  )
  expect(section).toBeDefined()
  expect(
    projects.arrangement.find((node) => node.id === project!.id)?.parent,
  ).toBe(section!.id)
  expect(await wirePreferences()).toMatchObject(expected.insightPreferences)

  // On screen: the renamed one in the list, and open with its records.
  await openHistory(page)
  await expect(chatRow(page, renamed.id)).toContainText(expected.renamed.title)
  await openChat(page, renamed.id)
  await expect(readerTitle(page)).toHaveText(expected.renamed.title)
  await expect(transcript(page).first()).toBeVisible()

  // Search finds the person's and the agents' words in their conversation;
  // a put-away one with the filter a person uses to see put-away ones.
  for (const { nativeId, allowed } of expected.search) {
    const chat = saved.get(nativeId)!
    const id = chat.id
    const flags = chat.archived ? ['archived'] : chat.trashed ? ['trash'] : []
    for (const word of allowed) {
      const found = await wireSearch({
        query: word,
        filters: { harnesses: [], flags, range: 'all', timeZone: await zone() },
      })
      expect(found.order, `${word} in ${nativeId}`).toContain(id)
    }
  }
})

test('a second start opens the rebuilt archive without rebuilding it', async ({
  page,
}) => {
  test.setTimeout(600_000)
  const rebuilt = statSync(readModel()).ino
  await killAndRestartApp()
  const events = await recordBridgeEvents<ArchiveUpgradeProgress>(CHANNEL)
  try {
    await page.goto('/')
    await expect(
      page.getByRole('navigation', { name: 'Main navigation' }),
    ).toBeVisible({ timeout: 120_000 })
  } finally {
    events.close()
  }
  expect(
    events.all.filter((event) => CONVERSATION_PHASES.includes(event.phase)),
  ).toEqual([])
  expect(statSync(readModel()).ino).toBe(rebuilt)
  const saved = await everyConversation()
  expect(saved.size).toBe(expected.conversations)
  expect(saved.get(expected.renamed.nativeId)?.title).toBe(
    expected.renamed.title,
  )
})
