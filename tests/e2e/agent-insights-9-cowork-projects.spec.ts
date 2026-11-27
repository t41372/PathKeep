/**
 * The project of a Cowork conversation (`agent-history.md` §5.9), and the
 * suggestion a Cowork conversation that picked two folders makes, on the
 * archive the agent projects left.
 *
 * A local Cowork session runs in its own `outputs` folder in the Claude
 * desktop app's data; the folders the person picked for it are on its card
 * (`userSelectedFolders`). The fixture's `cowork` scene has a git
 * repository (`quilt-shop`, with a Codex conversation) and a folder that
 * is no repository (`fabric-swatches`, with a Claude Code one), and four
 * sessions: one that picked the repository's `docs` folder, one that
 * picked the plain folder and then the repository, one that picked none,
 * and one whose card is gone. The `claudeDesktop` scene's Cowork task
 * picked `trip-notes`.
 *
 * Proves, after a backup that reads `.git` (the backups before it don't):
 * - a session that picked one folder counts where that folder does: the
 *   `docs` folder is the repository's, and `trip-notes` a project of its
 *   own;
 * - of several folders, the one inside a git repository counts when
 *   exactly one is;
 * - a session that picked none, or has no card, counts in Loose folders;
 * - no `outputs` folder is a project;
 * - the plain folder is suggested for the repository's project,
 *   "Used together in Cowork", from one session, on screen as well.
 * Puts `.git` back the way it found it; the archive keeps what the backup
 * read of the folders' `.git`.
 */
import { expect, test } from '@playwright/test'
import {
  agentRunWhole,
  newestRunRef,
  openBackupPage,
  waitForRunAfter,
} from './support/agent-backup'
import { agentChat, chatRow, savedChat } from './support/agent-chats'
import { wireProjectList } from './support/agent-projects'
import { agentSettings } from './support/agent-tools'
import { unlockIfLocked } from './support/app'
import { backend, fixture } from './support/fixture'

interface WireSuggestion {
  id: string
  kind: string
  fromFolder: string
  intoProjectId: string
  intoDisplayName: string
  fromConversationCount: number
  evidence: { sessionCount?: number }
  decision: string
}

async function setReadGit(readGit: boolean) {
  const { policyToken } = await agentSettings()
  await backend('update_agent_sources', {
    request: { expectedToken: policyToken, readGit },
  })
}

/** A folder as the projects page writes it, `~` for the home folder. */
function tilde(folder: string, home: string | null) {
  if (!home) return folder
  const base = home.replace(/\/+$/, '')
  return folder.startsWith(`${base}/`)
    ? `~/${folder.slice(base.length + 1)}`
    : folder
}

test('a Cowork conversation counts in the folder the person picked for it', async ({
  page,
}, testInfo) => {
  test.setTimeout(300_000)
  const { agents } = fixture()
  const scene = agents.scenes.cowork
  const trip = agents.scenes.claudeDesktop.cowork
  const folderOf = (key: string) =>
    agents.projects.find((project) => project.key === key)!.folder
  const settings = await agentSettings()
  expect(settings.policy.enabledTools).toEqual(
    expect.arrayContaining(['claude-code', 'codex']),
  )
  try {
    // A backup that reads `.git`, so the repository is known as one.
    await setReadGit(true)
    await openBackupPage(page)
    const previous = await newestRunRef()
    await page.getByRole('button', { name: 'Back up now' }).click()
    const run = await waitForRunAfter(previous)
    expect((await agentRunWhole(run.runRef)).readGit).toBe(true)

    const list = await wireProjectList()
    const projectOf = (key: string) => {
      const found = list.items.find((item) => item.mainFolder === folderOf(key))
      expect(found, `${key} is a project`).toBeDefined()
      return found!
    }
    const repository = projectOf(scene.repository)
    const plain = projectOf(scene.plain)
    const loose = list.items.find((item) => item.kind === 'scratch')
    expect(loose, 'Loose folders').toBeDefined()
    expect(repository.kind).toBe('repo')
    expect(plain.kind).toBe('folder')
    const inRepository = scene.sessions.filter(
      (session) => session.project === scene.repository,
    )
    expect(repository.conversationCount).toBe(1 + inRepository.length)
    expect(plain.conversationCount, 'its own conversation only').toBe(1)
    expect(
      list.items.filter(
        (item) =>
          item.conversationCount > 0 &&
          item.mainFolder?.includes('/local-agent-mode-sessions/'),
      ),
      'no Cowork outputs folder is a project',
    ).toEqual([])

    for (const session of scene.sessions) {
      const chat = await savedChat(agentChat(session.conversation))
      expect(chat.project?.id, session.conversation).toBe(
        session.project === null ? loose!.id : projectOf(session.project).id,
      )
    }
    const tripChat = await savedChat(agentChat(trip.conversation))
    expect(tripChat.project?.id, 'the trip-notes task').toBe(
      projectOf(trip.project).id,
    )
    for (const [key, project] of [
      [scene.inRepository.conversation, repository],
      [scene.inPlain.conversation, plain],
    ] as const)
      expect((await savedChat(agentChat(key))).project?.id, key).toBe(
        project.id,
      )

    // The one session that picked both folders suggests the plain one for
    // the repository's project.
    const { items } = await backend<{ items: WireSuggestion[] }>(
      'list_agent_project_suggestions',
      { request: {} },
    )
    const cowork = items.filter((item) => item.kind === 'coworkSelectedFolders')
    expect(cowork).toHaveLength(1)
    expect(cowork[0]).toMatchObject({
      fromFolder: folderOf(scene.suggestion.from),
      intoProjectId: projectOf(scene.suggestion.into).id,
      fromConversationCount: 1,
      evidence: { sessionCount: scene.suggestion.sessions },
      decision: 'pending',
    })

    await page.goto('/#/agent/projects?review=1')
    await unlockIfLocked(page)
    const sheet = page.getByRole('dialog', {
      name: 'Folders that may belong to the same project',
    })
    const card = sheet.locator(`article[data-suggestion-id="${cowork[0].id}"]`)
    await expect(card).toContainText('Used together in Cowork')
    await expect(card).toContainText(
      `Add ${tilde(folderOf(scene.suggestion.from), list.homeFolder)} to “${repository.displayName}”?`,
    )
    await expect(card).toContainText('1 conversation')
    await expect(card).toContainText(
      '1 Cowork conversation picked both folders',
    )
    await testInfo.attach('the Cowork suggestion', {
      body: await page.screenshot(),
      contentType: 'image/png',
    })
    await page.keyboard.press('Escape')

    // The repository's page lists its Codex conversation and both sessions.
    await page.goto(`/#/agent/projects/${encodeURIComponent(repository.id)}`)
    await unlockIfLocked(page)
    await expect(
      page.getByRole('heading', { name: repository.displayName, level: 1 }),
    ).toBeVisible()
    for (const key of [
      scene.inRepository.conversation,
      ...inRepository.map((session) => session.conversation),
    ])
      await expect(
        chatRow(page, (await savedChat(agentChat(key))).id),
        key,
      ).toBeVisible()
    await testInfo.attach('the repository’s project', {
      body: await page.screenshot(),
      contentType: 'image/png',
    })
  } finally {
    await setReadGit(settings.policy.readGit)
  }
})
