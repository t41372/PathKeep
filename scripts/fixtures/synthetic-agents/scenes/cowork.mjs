/**
 * Responsibilities: local Cowork sessions in the Claude desktop app and
 * the folders the person picked for them: one folder inside a git
 * repository Codex also works in; a folder that is no repository and that
 * repository together; none; and a session whose card is gone. Codex's
 * conversation in the repository and a Claude Code conversation in the
 * other folder give both folders projects of their own. The facts say
 * which project each session belongs in, and the suggestion the session
 * with two folders makes.
 * Not responsible for: the formats (formats/), or the folders themselves
 * (projects.mjs).
 */

import path from 'node:path'
import { dayAt, uuid4 } from '../basics.mjs'
import { begin, count, finish, mark, word } from '../context.mjs'
import { claudeTimeline, writeClaude } from '../formats/claude-code.mjs'
import { writeCodex } from '../formats/codex.mjs'
import {
  COWORK_VERSION,
  coworkSession,
  writeCowork,
} from '../formats/cowork.mjs'
import { projectFolder } from '../projects.mjs'

const REPOSITORY = 'quilt-shop'
const PLAIN = 'fabric-swatches'

/**
 * One Cowork session in `workspace`: the person's message, a read of the
 * first folder they picked when there is one, and the reply. `picked` is
 * the card's `userSelectedFolders`; null writes no card. `natural` is the
 * session's word in presentable data.
 */
function session(
  ctx,
  workspace,
  { key, days, picked, ask, read, reply, natural },
) {
  const start = dayAt(ctx.today, days, 16, 30)
  const c = begin(ctx, key, 'claude-code', null, start)
  c.root = 'claude-desktop'
  const w = word(c, natural)
  const folder = coworkSession(workspace, c.random)
  c.cwd = folder.outputs
  const sessionId = uuid4(c.random)
  const base = {
    sessionId,
    cwd: c.cwd,
    model: 'claude-sonnet-5',
    entrypoint: 'local-agent',
    version: COWORK_VERSION,
  }
  const events = [{ at: 0, prompt: `${ask}${mark(c, w)}` }]
  if (read)
    events.push({
      at: 7,
      call: 'Read',
      input: { file_path: path.join(read.folder, read.file) },
      result: read.text,
      took: 1,
    })
  events.push({ at: 95, say: reply })
  const timeline = claudeTimeline(base, start, events, c.state)
  count(c, timeline)
  const transcript = writeCowork(
    c,
    folder,
    sessionId,
    timeline.rows,
    picked && { userSelectedFolders: picked },
  )
  finish(c, sessionId)
  return { conversation: c.key, transcript, card: picked ? folder.card : null }
}

/**
 * The Cowork scene, its sessions in `workspace` (the Claude desktop app's
 * folder of the account's local Cowork sessions). A session's project, by
 * the rule of `agent-history.md` §5.9: the one folder it picked, grouped
 * as any folder is (inside the repository, so the repository's); of
 * several, the one inside a git repository when exactly one is; none, or
 * no card, the loose folders (`project` null). The session that picked
 * both folders suggests adding the other one to the repository's project,
 * from one session.
 */
export function coworkScene(ctx, workspace) {
  const repository = projectFolder(ctx.home, REPOSITORY)
  const plain = projectFolder(ctx.home, PLAIN)

  const codex = begin(
    ctx,
    'codex-quilt-shop',
    'codex',
    REPOSITORY,
    dayAt(ctx.today, 36, 10, 0),
  )
  const shopWord = word(codex, 'listing')
  writeCodex(codex, [
    {
      user: `Add a size filter to the quilt listing page${mark(codex, shopWord)}.`,
      steps: [
        {
          tool: 'run',
          arg: 'rg -n "sizes" src/listing.js',
          out: '12:  const sizes = quilt.sizes\n',
        },
        {
          text: 'The listing page filters by size now: single, double and king.',
        },
      ],
    },
  ])

  const swatches = begin(
    ctx,
    'claude-fabric-swatches',
    'claude-code',
    PLAIN,
    dayAt(ctx.today, 35, 11, 15),
  )
  const swatchWord = word(swatches, 'swatch photos')
  writeClaude(
    swatches,
    [
      {
        user: `Rename the swatch photos by fabric and colour${mark(swatches, swatchWord)}.`,
        steps: [
          {
            tool: 'run',
            arg: 'ls *.jpg | head -n 3',
            out: 'IMG_0412.jpg\nIMG_0413.jpg\nIMG_0414.jpg\n',
          },
          {
            text: 'Renamed 48 photos, for example IMG_0412.jpg to linen-ochre.jpg.',
          },
        ],
      },
    ],
    { model: 'claude-sonnet-5' },
  )

  const docs = path.join(repository, 'docs')
  const sessions = [
    {
      ...session(ctx, workspace, {
        key: 'cowork-repository-folder',
        days: 34,
        picked: [docs],
        ask: 'Write a care guide for the quilts from the notes in this folder.',
        read: {
          folder: docs,
          file: 'care-notes.md',
          text: '     1\t- cold wash, no softener\n     2\t- dry flat\n',
        },
        reply:
          'Saved care-guide.md: wash cold without softener and dry the quilts flat.',
        natural: 'softener',
      }),
      picked: [docs],
      project: REPOSITORY,
    },
    {
      ...session(ctx, workspace, {
        key: 'cowork-two-folders',
        days: 33,
        picked: [plain, repository],
        ask: 'Add the new swatches from my swatch folder to the shop’s fabric list.',
        read: {
          folder: plain,
          file: 'swatches.csv',
          text: '     1\tname,colour\n     2\tlinen,ochre\n     3\tcotton,teal\n',
        },
        reply:
          'Added linen in ochre and cotton in teal to the shop’s fabric list.',
        natural: 'cotton',
      }),
      picked: [plain, repository],
      project: REPOSITORY,
    },
    {
      ...session(ctx, workspace, {
        key: 'cowork-no-folder',
        days: 32,
        picked: [],
        ask: 'Draft a short thank-you note for customers who order a second time.',
        reply:
          'Here is a draft: “Thank you for coming back to us. Your second quilt ships with a free pillowcase.”',
        natural: 'pillowcase',
      }),
      picked: [],
      project: null,
    },
    {
      ...session(ctx, workspace, {
        key: 'cowork-no-card',
        days: 31,
        picked: null,
        ask: 'Suggest five names for a winter quilt collection.',
        reply:
          'Frost Fair, Hearthside, Long Night, Snow Lantern and Woodsmoke.',
        natural: 'Woodsmoke',
      }),
      picked: null,
      project: null,
    },
  ]
  return {
    repository: REPOSITORY,
    plain: PLAIN,
    inRepository: { conversation: codex.key },
    inPlain: { conversation: swatches.key },
    sessions,
    suggestion: { from: PLAIN, into: REPOSITORY, sessions: 1 },
  }
}
