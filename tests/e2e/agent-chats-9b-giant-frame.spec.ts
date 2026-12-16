/**
 * A very large Codex conversation in the reader (`agent-history.md` §4.5):
 * one whose rollout is a single zstd frame of more than 32 MiB once
 * decoded, so the reader shows it from pages built at backup instead of
 * replaying the backup. Those pages keep only what was said: the prompt,
 * the reply, the reasoning, and each call's one-line argument. A tool's
 * output and the text Codex put in itself are left to the backed-up
 * records and read when the person opens them.
 *
 * Backs up the fixture's giant Codex conversation (`scenes.giantFrame`,
 * written here by `addGiantCodexConversation`), then proves:
 * - on the wire, the window from the pages leaves out every call's input
 *   and output and the AGENTS.md text (`omitted`, with their sizes and the
 *   call's command as its label) and keeps the prompt, the reply and the
 *   reasoning; read `fromEvidence`, the same rows have the same parts in
 *   the same places, all with their text;
 * - the reader opens at the reply; the folded calls say their commands and
 *   the edit, whose patch the pages leave out, says the file it changed (the
 *   HTML export reads the backup, where the patch itself names it); opening
 *   a call reads its output from the backup and shows it, and opening the
 *   edit reads its diff from the backup;
 * - the AGENTS.md text folds to "Text the tool added" and shows once
 *   opened;
 * - ⌘F still finds a word that only one call's output holds: it opens that
 *   call, reads the output and lights the word;
 * - ⌘F finds what was said first, wherever it is: the reply at the end
 *   arrives before the scan reaches an output word earlier on; once both
 *   are in, they are numbered in the conversation's order and the reply,
 *   found first, stays the current one.
 *
 * Runs last in the agent-chats project: the conversation it adds is in the
 * fixture's facts for the projects after it.
 */
import { readFileSync } from 'node:fs'
import { expect, test, type Page } from '@playwright/test'
import {
  addGiantCodexConversation,
  type GiantFrameScene,
} from '../../scripts/fixtures/synthetic-agents.mjs'
import {
  newestRunRef,
  openBackupPage,
  waitForRunAfter,
} from './support/agent-backup'
import {
  agentChat,
  exportConversation,
  openChat,
  savedChat,
  transcript,
  wireHeader,
  wireWindow,
} from './support/agent-chats'
import {
  findHighlights,
  wireFind,
  wireFindFrames,
  type FoundMatch,
} from './support/agent-search'
import { fixture, replaceAgents } from './support/fixture'
import { searchFor } from './support/search-box'

test.describe.configure({ mode: 'serial' })

interface WirePart {
  kind: 'text' | 'thinking' | 'callInput' | 'callResult'
  text: string
  omitted?: { bytes: number; label: string | null } | null
}
interface WireEdit {
  addedLines: number | null
  diff: string | null
}
interface WireRow {
  sourceId: string
  ordinal: number
  kind: string
  role: string | null
  parts: WirePart[]
  operations: { kind: string; name?: string; edit?: WireEdit }[]
}

const findBar = (page: Page) =>
  page.getByRole('search', { name: 'Find in this conversation' })
const findInput = (page: Page) =>
  findBar(page).getByRole('textbox', { name: 'Find in this conversation' })
const command = (n: number) => `cat logs/export-${n}.log`

let scene: GiantFrameScene

async function giantChat() {
  return savedChat(agentChat(scene.conversation))
}

/** Every row of the conversation, from the pages or from the backup. */
async function rows(id: string, fromEvidence: boolean) {
  const header = await wireHeader(id)
  const window = await wireWindow<WireRow>({
    id,
    publication: header.publication,
    anchor: { kind: 'start' },
    limit: 200,
    ...(fromEvidence ? { fromEvidence: true } : {}),
  })
  expect(window.total, 'the whole conversation fits one window').toBe(
    window.rows.length,
  )
  return window.rows
}

const partsOf = (list: WireRow[]) => list.flatMap((row) => row.parts)
const editOf = (list: WireRow[]) =>
  list
    .flatMap((row) => row.operations)
    .find((op) => op.kind === 'call' && op.name === 'apply_patch')?.edit
const holding = (list: WireRow[], word: string) =>
  partsOf(list).filter((part) => part.text.includes(word))

test('a giant Codex conversation is backed up', async ({ page }) => {
  test.setTimeout(240_000)
  const agents = addGiantCodexConversation(fixture().agents)
  scene = agents.scenes.giantFrame!
  replaceAgents(agents)
  await openBackupPage(page)
  const previous = await newestRunRef()
  await page.getByRole('button', { name: 'Back up now' }).click()
  const run = await waitForRunAfter(previous, 180_000)
  expect(run.result).toBe('success')
  const chat = await giantChat()
  expect((await wireHeader(chat.id)).summary.harness).toBe('codex')
})

test('its pages keep what was said and leave the rest to the backup', async () => {
  scene ??= fixture().agents.scenes.giantFrame!
  const chat = await giantChat()
  const paged = await rows(chat.id, false)
  const full = await rows(chat.id, true)

  // What was said is in the pages, whole.
  for (const word of [scene.prompt, scene.reply, scene.thinking])
    expect(holding(paged, word).length, word).toBeGreaterThan(0)
  for (const part of partsOf(paged).filter((p) => p.text))
    expect(part.omitted ?? null).toBeNull()
  // Both sections of the reasoning item, each a part of its own. (Codex's
  // agent_reasoning events repeat them; only one copy is kept as said.)
  const reasoning = paged.find((row) => row.kind === 'response_item.reasoning')
  const sections = reasoning?.parts.filter((part) => part.kind === 'thinking')
  expect(sections).toHaveLength(2)
  for (const part of sections ?? []) expect(part.omitted ?? null).toBeNull()

  // Calls, outputs and the AGENTS.md text are left out, with their sizes.
  const inputs = partsOf(paged).filter((part) => part.kind === 'callInput')
  const outputs = partsOf(paged).filter((part) => part.kind === 'callResult')
  expect(inputs).toHaveLength(scene.calls)
  expect(outputs).toHaveLength(scene.calls)
  for (const [index, part] of inputs.entries()) {
    expect(part.text).toBe('')
    // The shell's argv joined, as the reader shows any call's argument; a
    // patch names no argument.
    expect(part.omitted?.label ?? null).toBe(
      index < scene.logs ? `bash -lc ${command(index + 1)}` : null,
    )
  }
  for (const [index, part] of outputs.entries()) {
    expect(part.text).toBe('')
    expect(part.omitted?.bytes).toBeGreaterThan(
      index < scene.logs ? 1_000_000 : 0,
    )
  }
  // The edit keeps its counts; its diff is read from the backup.
  expect(editOf(paged)).toMatchObject({
    addedLines: scene.edit.lines.length,
    diff: null,
  })
  expect(editOf(full)?.diff).toContain(`+${scene.edit.lines[2]}`)
  for (const word of [scene.toolOutput, scene.injected])
    expect(holding(paged, word), word).toHaveLength(0)
  expect(
    partsOf(paged).some(
      (part) => part.kind === 'text' && part.omitted && !part.omitted.label,
    ),
    'the AGENTS.md text is left out',
  ).toBe(true)

  // Read from the backup, the same parts are in the same places.
  expect(full.map((row) => `${row.sourceId}:${row.ordinal}`)).toEqual(
    paged.map((row) => `${row.sourceId}:${row.ordinal}`),
  )
  for (const [index, row] of full.entries()) {
    expect(row.parts.map((part) => part.kind)).toEqual(
      paged[index].parts.map((part) => part.kind),
    )
    for (const [at, part] of paged[index].parts.entries())
      if (part.text) expect(row.parts[at].text).toBe(part.text)
  }
  for (const part of partsOf(full)) expect(part.omitted ?? null).toBeNull()
  // (The output word is past what a window shows of a 1 MiB output; find
  // reaches it, below.)
  expect(holding(full, scene.injected), scene.injected).toHaveLength(1)

  await test.info().attach('the window from the pages and from the backup', {
    body: JSON.stringify(
      {
        paged: paged.map((row) => ({
          ordinal: row.ordinal,
          parts: row.parts.map((part) => ({
            kind: part.kind,
            text: part.text.slice(0, 120),
            omitted: part.omitted ?? null,
          })),
        })),
        fromEvidence: full.map((row) => ({
          ordinal: row.ordinal,
          parts: row.parts.map((part) => ({
            kind: part.kind,
            bytes: part.text.length,
          })),
        })),
      },
      null,
      2,
    ),
    contentType: 'application/json',
  })
})

test('the reader shows it, and an opened call reads its output from the backup', async ({
  page,
}, testInfo) => {
  scene ??= fixture().agents.scenes.giantFrame!
  const chat = await giantChat()
  await openChat(page, chat.id)
  const view = transcript(page)
  await expect(view.getByText(scene.reply, { exact: false })).toBeVisible({
    timeout: 30_000,
  })

  // The calls fold into one line; open, each says its command.
  await view
    .getByRole('button', { name: new RegExp(`^Used ${scene.calls} tools`) })
    .click()
  const last = view.getByRole('button', {
    name: new RegExp(command(scene.logs).replace(/[.]/g, '\\.')),
  })
  await expect(last).toBeVisible()
  await last.click()
  await expect(last).toHaveAttribute('aria-expanded', 'true')
  await expect(
    view.getByText(`logs/export-${scene.logs}.log batch 1 wrote`, {
      exact: false,
    }),
  ).toBeVisible({ timeout: 30_000 })
  await testInfo.attach('an opened call, its output read from the backup', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })

  // The edit says its file and counts; opened, its diff is read from the
  // backup.
  const edit = view.getByRole('button', { name: /apply_patch/ })
  await expect(edit).toContainText(scene.edit.file)
  await expect(edit).toContainText(`+${scene.edit.lines.length}`)
  await edit.click()
  await expect(view.getByText(scene.edit.lines[2])).toBeVisible({
    timeout: 30_000,
  })
  await testInfo.attach('the edit, its diff read from the backup', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })
  // The HTML export reads the calls from the backup, not the pages: the
  // edit's line is its patch, which names the file.
  const html = await exportConversation(page, /^HTML/, 'html')
  const labels = [
    ...readFileSync(html.path, 'utf8').matchAll(
      /<span class="arg">([^<]*)<\/span>/g,
    ),
  ].map((match) => match[1])
  expect(labels.some((text) => text.includes(scene.edit.file))).toBe(true)

  // The text Codex put in folds to one line and reads when opened.
  // The text Codex put in: open each fold.
  const added = view.getByRole('button', { name: /^Text the tool added · / })
  await expect(added.first()).toBeAttached()
  for (const fold of await added.all()) {
    await fold.scrollIntoViewIfNeeded()
    await fold.click()
  }
  await expect(view.getByText(scene.injected, { exact: false })).toBeVisible({
    timeout: 30_000,
  })
  await testInfo.attach('the AGENTS.md text, opened', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })
})

test('⌘F finds a word only a call’s output holds, and reads it to light it', async ({
  page,
}, testInfo) => {
  scene ??= fixture().agents.scenes.giantFrame!
  const chat = await giantChat()
  const occurrences = await wireFind(chat.id, scene.toolOutput)
  expect(occurrences, 'one call’s output says it').toBe(1)

  await openChat(page, chat.id)
  await page.keyboard.press('ControlOrMeta+f')
  await expect(findInput(page)).toBeFocused()
  await searchFor(findInput(page), scene.toolOutput)
  await expect(findBar(page)).toContainText('1 / 1', { timeout: 30_000 })
  await expect
    .poll(async () => (await findHighlights(page)).current?.toLowerCase(), {
      timeout: 30_000,
    })
    .toBe(scene.toolOutput.toLowerCase())
  await expect(
    transcript(page).getByRole('button', {
      name: new RegExp(command(scene.toolOutputCall).replace(/[.]/g, '\\.')),
      expanded: true,
    }),
  ).toBeVisible()
  await testInfo.attach('the word in a call’s output, found and lit', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })
})

test('⌘F finds what was said first, then the scan brings the rest in order', async ({
  page,
}, testInfo) => {
  scene ??= fixture().agents.scenes.giantFrame!
  const chat = await giantChat()
  // The reply ends the conversation; the output word is in call 20 of 34.
  const query = `/${scene.reply}|${scene.toolOutput}/`
  const wire = await wireFindFrames(chat.id, query)
  // The highlight counts UTF-8 bytes, and the text around a match need not
  // be ASCII.
  const words = (match: FoundMatch) =>
    Buffer.from(match.text)
      .subarray(match.highlight[0], match.highlight[1])
      .toString()
      .toLowerCase()
  const arrival = wire.arrived.map(words)
  expect(arrival[0], 'what was said arrives first').toBe(
    scene.reply.toLowerCase(),
  )
  expect(arrival).toContain(scene.toolOutput.toLowerCase())
  expect(wire.hits, 'each occurrence counted once').toBe(2)

  await openChat(page, chat.id)
  await page.keyboard.press('ControlOrMeta+f')
  await searchFor(findInput(page), query)
  // The reply is current from the start and stays so once the output word,
  // earlier in the conversation, comes in ahead of it.
  await expect(findBar(page)).toContainText('2 / 2', { timeout: 30_000 })
  await expect
    .poll(async () => (await findHighlights(page)).current?.toLowerCase())
    .toBe(scene.reply.toLowerCase())
  await page.keyboard.press('Enter')
  await expect(findBar(page)).toContainText('1 / 2')
  await expect
    .poll(async () => (await findHighlights(page)).current?.toLowerCase(), {
      timeout: 30_000,
    })
    .toBe(scene.toolOutput.toLowerCase())
  await testInfo.attach('the output word, number 1 of 2', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })
})
