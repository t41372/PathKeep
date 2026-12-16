/**
 * Devin, a tool that turns up after Agent conversations were turned on
 * (`agent-history.md`, Devin Local): its database appears under the fake
 * home, the backup page offers it, a look at its folder comes before
 * anything is saved, and the backup reads the sessions Devin keeps in one
 * SQLite database (`scripts/fixtures/synthetic-agents/devin.mjs`).
 *
 * Proves:
 * - switching Devin on asks for a look at its folder first; the look lists
 *   Devin's folder, and Add approves it;
 * - the backup saves both sessions, and Devin's part of it is read in full:
 *   no warning and no note for Devin;
 * - the reader shows the session's main line: the prompt, the edit call
 *   with its result and the file change it made, and the answer the
 *   session ended on; not the answer on the branch Devin left, and not the
 *   subagent's reply;
 * - the subagents Devin keeps inside the session are listed with the
 *   session's subagents; one opens in the side sheet at its own line (its
 *   task, sent by a program, and its reply; not the main line's answer), and
 *   the sheet says how PathKeep keeps it;
 * - find in the session reaches words only a subagent wrote: the sheet
 *   opens at its line, with them lit, not the raw records; in the long one,
 *   never opened before, the sheet opens where they are, past its first
 *   window of rows, not at its top;
 * - an address that opens the session at a record of the long subagent (what
 *   a search hit links to), loaded afresh, opens the sheet at that record,
 *   not the raw records: the session's subagents are read before it is
 *   placed;
 * - with Devin's folder deleted and another backup run, the session reads
 *   the same as before, and its subagent still opens: the reader works
 *   from what PathKeep saved.
 *
 * Runs after agent-antigravity and before wipe: the sessions it adds would
 * change what the specs before it count. Antigravity's folders are gone by
 * then, so a backup here can end as partial for Antigravity; this spec
 * checks Devin's part. It deletes the folder it wrote.
 */
import { expect, test, type Page, type Response } from '@playwright/test'
import {
  DEVIN,
  removeDevin,
  writeDevin,
} from '../../scripts/fixtures/synthetic-agents/devin.mjs'
import {
  agentRunWhole,
  agentRuns,
  openBackupPage,
  waitForRunAfter,
} from './support/agent-backup'
import {
  openChat,
  personRows,
  programRows,
  readerRow,
  readerTitle,
  rowText,
  transcript,
  wireHeader,
  wireList,
  wireTranscript,
  type WireRow,
} from './support/agent-chats'
import { findHighlights } from './support/agent-search'
import { unlockIfLocked } from './support/app'
import { backend, fixture } from './support/fixture'
import { searchFor } from './support/search-box'

/** Devin is not one of the generator's tools (`AgentTool`); the wire names it. */
const TOOL = 'devin'
const isDevin = (tool: string | null | undefined) => tool === TOOL
const findBar = (page: Page) =>
  page.getByRole('search', { name: 'Find in this conversation' })
const findInput = (page: Page) =>
  findBar(page).getByRole('textbox', { name: 'Find in this conversation' })

const SHEET_LINE =
  'This subagent ran inside the conversation and has no record file of its own. PathKeep shows it from the conversation’s saved records.'

interface InSessionSubagent {
  agentId: string
  target: { id: string; branch: string; leaf: number }
}

async function backUpNow(page: Page) {
  const [previous] = await agentRuns(1)
  await openBackupPage(page)
  await page.getByRole('button', { name: 'Back up now' }).click()
  return waitForRunAfter(previous?.runRef)
}

/** What a run said about Devin: its outcome, and its warnings and notes. */
async function devinPart(runRef: string) {
  const detail = await agentRunWhole(runRef)
  return {
    availability: detail.perTool?.find((item) => isDevin(item.tool))
      ?.availability,
    warnings: detail.warnings.filter((warning) => isDevin(warning.tool)),
    notes: detail.notes.filter((note) => isDevin(note.tool)),
  }
}

/** Devin's saved sessions, by Devin's own session ID. */
async function savedDevin() {
  const rows = await wireList({ harnesses: [TOOL] })
  const byNative = new Map<string, (typeof rows)[number]>()
  for (const row of rows) {
    const native = (await wireHeader(row.id)).nativeSessionId
    if (native) byNative.set(native, row)
  }
  return byNative
}

/** The subagents a session keeps inside it, every page. */
async function wireInSession(id: string) {
  const { publication } = await wireHeader(id)
  const subagents: InSessionSubagent[] = []
  let after: string | null = null
  do {
    const page: {
      publication: string
      inSessionSubagents: InSessionSubagent[]
      inSessionSubagentsAfter: string | null
    } = await backend('list_agent_conversation_branches', {
      request: {
        id,
        publication,
        ...(after ? { inSessionSubagentsAfter: after } : {}),
      },
    })
    expect(page.publication).toBe(publication)
    subagents.push(...page.inSessionSubagents)
    after = page.inSessionSubagentsAfter
  } while (after)
  return { publication, subagents }
}

/** Every row of the line that ends at `target`, read as the sheet reads it. */
async function wireLine(
  target: InSessionSubagent['target'],
  publication: string,
) {
  const rows: WireRow[] = []
  let anchor: Record<string, unknown> = { kind: 'start' }
  for (;;) {
    const window = await backend<{ rows: WireRow[]; next: number | null }>(
      'read_agent_conversation_window',
      {
        request: {
          ...target,
          publication,
          view: 'visible',
          anchor,
          limit: 200,
        },
      },
    )
    rows.push(...window.rows)
    if (window.next === null) return rows
    anchor = { kind: 'rank', rank: window.next }
  }
}

/** What the reader shows of a conversation, for comparing before and after. */
function shape(rows: readonly WireRow[]) {
  return rows.map((row) => ({
    sender: row.sender,
    role: row.role,
    parts: row.parts.map((part) => `${part.kind}:${part.text}`),
  }))
}

const texts = (rows: readonly WireRow[]) =>
  rows.flatMap((row) => row.parts.map((part) => part.text)).join('\n')

function inSessionNamed(subagents: InSessionSubagent[], agentId: string) {
  const found = subagents.find((item) => item.agentId === agentId)
  if (!found) throw new Error(`no subagent ${agentId} kept inside the session`)
  return found
}

/** Opens a subagent kept inside the session from the end of the reader's transcript. */
async function openSubagent(page: Page, name: string) {
  const block = await readerRow(
    page,
    'Subagents that ran inside this conversation',
  )
  await block.getByRole('button', { name: new RegExp(name) }).click()
  const sheet = page.getByRole('dialog', { name })
  await expect(sheet).toBeVisible()
  return sheet
}

test.afterAll(() => {
  removeDevin(fixture().agents.home)
})

test('Devin’s sessions are backed up and read from the backup, with a subagent kept inside a session', async ({
  page,
}, testInfo) => {
  // Several backups, each reading every tool's files with the E2E's 0.3 s delay per file
  // (about 130 files here): a minute or so each.
  test.setTimeout(900_000)
  const home = fixture().agents.home
  const { cli } = writeDevin(home)

  // Switching the tool on asks for a look at its folder before anything is saved.
  await openBackupPage(page)
  const row = page
    .getByRole('region', { name: 'Sources' })
    .locator(`li[data-tool="${TOOL}"]`)
  await expect(row).toContainText('Devin')
  const toggle = row.getByRole('switch', { name: 'Back up Devin' })
  await expect(async () => {
    await page.reload()
    await expect(toggle).toBeEnabled({ timeout: 2_000 })
  }).toPass({ timeout: 30_000 })
  await expect(toggle).not.toBeChecked()
  await toggle.click()
  const look = page.getByRole('dialog', { name: 'Back up Devin' })
  await expect(look).toBeVisible()
  await expect(look.getByText(cli)).toBeVisible({ timeout: 60_000 })
  await testInfo.attach('the look at Devin’s folder', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })
  await look.getByRole('button', { name: 'Add', exact: true }).click()
  await expect(look).toBeHidden()

  // The backup saves both sessions; Devin's part is read in full.
  const run = await backUpNow(page)
  expect(['success', 'partial']).toContain(run.result)
  const first = await devinPart(run.runRef)
  expect(first).toEqual({ availability: 'available', warnings: [], notes: [] })

  const saved = await savedDevin()
  const main = saved.get(DEVIN.main)
  const other = saved.get(DEVIN.other)
  expect(main?.title).toBe(DEVIN.mainTitle)
  expect(other?.title).toBe(DEVIN.otherTitle)
  if (!main || !other) throw new Error('Devin’s sessions were not saved')
  // Its subagents are counted with it, not listed as conversations of their own.
  expect(main.childCount).toBe(2)
  expect(saved.size).toBe(2)

  // The main line: the prompt, the edit with its result and change, the answer.
  const before = await wireTranscript(main.id)
  expect(personRows(before).map(rowText)).toEqual([DEVIN.prompt])
  expect(JSON.stringify(before)).toContain(DEVIN.callId)
  const result = before
    .flatMap((wire) => wire.parts)
    .find((part) => part.kind === 'callResult')
  expect(result?.text).toContain(DEVIN.file)
  expect(result?.text).toContain(DEVIN.added)
  const mainText = texts(before)
  expect(mainText).toContain(DEVIN.answer)
  expect(mainText).not.toContain(DEVIN.earlier)
  expect(mainText).not.toContain(DEVIN.subagentReply)
  expect(personRows(await wireTranscript(other.id)).map(rowText)).toEqual([
    DEVIN.otherPrompt,
  ])

  await openChat(page, main.id)
  await expect(readerTitle(page)).toHaveText(DEVIN.mainTitle)
  await expect(await readerRow(page, DEVIN.prompt)).toBeVisible()
  const tools = await readerRow(page, 'Used 1 tool')
  await tools.getByRole('button', { name: /^Used 1 tool/ }).click()
  await tools.getByRole('button', { name: new RegExp(DEVIN.callName) }).click()
  await expect(tools).toContainText(DEVIN.added)
  await expect(await readerRow(page, DEVIN.answer)).toBeVisible()
  await expect(transcript(page).getByText(DEVIN.earlier)).toHaveCount(0)
  await testInfo.attach('a Devin session in the reader', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })

  // The subagent kept inside the session: its own line, at its own head.
  const listed = await wireInSession(main.id)
  expect(listed.subagents.map((item) => item.agentId).sort()).toEqual(
    [DEVIN.subagent, DEVIN.walker].sort(),
  )
  const subagent = inSessionNamed(listed.subagents, DEVIN.subagent)
  expect(subagent.target.id).toBe(main.id)
  const line = await wireLine(subagent.target, listed.publication)
  expect(programRows(line).map(rowText)).toEqual([DEVIN.task])
  expect(personRows(line)).toHaveLength(0)
  expect(texts(line)).toContain(DEVIN.subagentReply)
  expect(texts(line)).not.toContain(DEVIN.answer)

  const sheet = await openSubagent(page, DEVIN.subagent)
  await expect(sheet.getByText(SHEET_LINE)).toBeVisible()
  const sheetRows = sheet.locator('[data-transcript]')
  await expect(
    sheet.locator('[data-sender="program"]', { hasText: DEVIN.task }),
  ).toBeVisible()
  await expect(sheetRows.getByText(DEVIN.subagentReply)).toBeVisible()
  await expect(sheetRows.getByText(DEVIN.answer)).toHaveCount(0)
  await testInfo.attach('Devin’s subagent in the side sheet', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })
  await page.keyboard.press('Escape')
  await expect(sheet).toHaveCount(0)
  await expect(readerTitle(page)).toHaveText(DEVIN.mainTitle)

  // Find reaches words only the subagent wrote: on its line, in the sheet.
  // Found as a phrase: unquoted, each of the two words is an occurrence.
  const words = 'seven trees'
  await page.keyboard.press('ControlOrMeta+f')
  await searchFor(findInput(page), `"${words}"`)
  const found = page.getByRole('dialog')
  await expect(
    found.getByRole('heading', { name: DEVIN.subagent }),
  ).toBeVisible({ timeout: 30_000 })
  await expect(found.getByRole('search')).toContainText('1 / 1')
  await expect
    .poll(async () => (await findHighlights(page)).current?.toLowerCase())
    .toBe(words)
  await expect(page.getByRole('region', { name: 'Raw records' })).toHaveCount(0)
  await testInfo.attach(
    'found in the subagent Devin keeps inside the session',
    {
      body: await page.screenshot(),
      contentType: 'image/png',
    },
  )
  // Esc closes find and leaves the sheet; Esc again closes the sheet.
  await page.keyboard.press('Escape')
  await expect(found.getByRole('search')).toHaveCount(0)
  await page.keyboard.press('Escape')
  await expect(found).toHaveCount(0)
  await expect(readerTitle(page)).toHaveText(DEVIN.mainTitle)

  // The long subagent, never opened: its words are past its first window of rows.
  const walker = inSessionNamed(listed.subagents, DEVIN.walker)
  const walkerLine = await wireLine(walker.target, listed.publication)
  expect(walkerLine).toHaveLength(DEVIN.walkerRows + 1)
  const deep = walkerLine.findIndex((row) =>
    row.parts.some((part) => part.text.includes(DEVIN.walkerWords)),
  )
  expect(deep).toBeGreaterThanOrEqual(100)
  await page.keyboard.press('ControlOrMeta+f')
  await searchFor(findInput(page), `"${DEVIN.walkerWords}"`)
  const deeper = page.getByRole('dialog', { name: DEVIN.walker })
  await expect(deeper.getByRole('search')).toContainText('1 / 1', {
    timeout: 30_000,
  })
  await expect
    .poll(async () => (await findHighlights(page)).current?.toLowerCase())
    .toBe(DEVIN.walkerWords)
  await expect(
    deeper.locator('[data-transcript]').getByText(DEVIN.walkerWords),
  ).toBeInViewport()
  await testInfo.attach('found deep in the long subagent', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })
  await page.keyboard.press('Escape')
  await page.keyboard.press('Escape')
  await expect(deeper).toHaveCount(0)

  // Opened afresh at a record of the long subagent, as a search hit links to it.
  // The link opens the subagent's sheet over History, and the sheet hides the
  // page from the accessibility tree: wait for the sheet, not History's heading.
  const record = walkerLine[deep]
  // The session's subagents arrive only after the reader has looked for the
  // record on the session's own line and not found it, as from a slow
  // archive: the record waits for them rather than opening the raw records.
  let subagentsMayCome!: () => void
  const subagentsHeld = new Promise<void>(
    (resolve) => (subagentsMayCome = resolve),
  )
  await page.route(
    '**/commands/list_agent_conversation_branches',
    async (route) => {
      await subagentsHeld
      await route.continue()
    },
  )
  // Where the record is on the session's own line: one row, from it.
  const lookedOnOwnLine = (response: Response) => {
    if (!response.url().endsWith('/commands/read_agent_conversation_window'))
      return
    const { request } = (response.request().postDataJSON() ?? {}) as {
      request?: {
        anchor?: { kind?: string }
        branch?: string
        before?: number
        limit?: number
      }
    }
    if (
      request?.anchor?.kind === 'record' &&
      request.branch === undefined &&
      request.before === 0 &&
      request.limit === 1
    )
      subagentsMayCome()
  }
  page.on('response', lookedOnOwnLine)
  await page.goto('about:blank')
  await page.goto(
    `/#/agent/chats?chat=${encodeURIComponent(main.id)}&at=${encodeURIComponent(
      `${record.ordinal}:${record.sourceId}`,
    )}`,
  )
  await unlockIfLocked(page)
  const atRecord = page.getByRole('dialog', { name: DEVIN.walker })
  await expect(
    atRecord.locator('[data-transcript]').getByText(DEVIN.walkerWords),
  ).toBeInViewport({ timeout: 30_000 })
  await expect(page.getByRole('region', { name: 'Raw records' })).toHaveCount(0)
  subagentsMayCome()
  page.off('response', lookedOnOwnLine)
  await page.unroute('**/commands/list_agent_conversation_branches')
  await testInfo.attach(
    'a record of the long subagent, opened from its address',
    {
      body: await page.screenshot(),
      contentType: 'image/png',
    },
  )
  await page.keyboard.press('Escape')
  await expect(atRecord).toHaveCount(0)
  await expect(readerTitle(page)).toHaveText(DEVIN.mainTitle)

  // Without Devin's folder, the next backup keeps both sessions, and they read the same.
  removeDevin(home)
  const after = await backUpNow(page)
  expect(['success', 'partial']).toContain(after.result)
  const kept = await savedDevin()
  expect(kept.get(DEVIN.main)?.id).toBe(main.id)
  expect(kept.get(DEVIN.other)?.id).toBe(other.id)
  expect(shape(await wireTranscript(main.id))).toEqual(shape(before))
  const again = await wireInSession(main.id)
  expect(again.subagents.map((item) => item.agentId).sort()).toEqual(
    [DEVIN.subagent, DEVIN.walker].sort(),
  )
  expect(
    shape(
      await wireLine(
        inSessionNamed(again.subagents, DEVIN.subagent).target,
        again.publication,
      ),
    ),
  ).toEqual(shape(line))

  await openChat(page, main.id)
  await expect(await readerRow(page, DEVIN.answer)).toBeVisible()
  const sheetAfter = await openSubagent(page, DEVIN.subagent)
  await expect(
    sheetAfter.locator('[data-transcript]').getByText(DEVIN.subagentReply),
  ).toBeVisible()
  await testInfo.attach('the subagent read from the backup', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })
  // The sheet is modal: the reader behind it is hidden until it closes.
  await page.keyboard.press('Escape')
  await expect(sheetAfter).toHaveCount(0)
  await expect(readerTitle(page)).toHaveText(DEVIN.mainTitle)
})
