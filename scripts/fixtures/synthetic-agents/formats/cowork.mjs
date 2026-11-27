/**
 * Responsibilities: where the Claude desktop app keeps a local Cowork
 * session and what it writes beside it: the session's folder
 * (`local-agent-mode-sessions/<account>/<workspace>/local_<id>/`), its
 * `outputs` folder, which is the transcript's working folder, the
 * transcript under the session's own `.claude`, and the card
 * `local_<id>.json` next to the folder. A card carries only keys the docs
 * name: `cliSessionId` (docs/architecture/research/agent-history/
 * claude-code.md), the folders the person picked (`userSelectedFolders`)
 * and, for a session a schedule started, `sessionType`
 * (docs/architecture/agent-history-core.md).
 * Not responsible for: the transcript's records (formats/claude-code.mjs),
 * or which folders a session picked (the scenes).
 */

import { mkdirSync } from 'node:fs'
import path from 'node:path'
import { jsonl, uuid4 } from '../basics.mjs'
import { put } from '../context.mjs'
import { claudeFolder } from './claude-code.mjs'

/** Claude Code version range the research saw in Cowork transcripts: 2.1.138–2.1.260. */
export const COWORK_VERSION = '2.1.260'

/**
 * A new session's folder in `workspace` (`…/<account>/<workspace>`), named
 * from `random`, with its `outputs` folder made.
 */
export function coworkSession(workspace, random) {
  const body = path.join(workspace, `local_${uuid4(random)}`)
  const outputs = path.join(body, 'outputs')
  mkdirSync(outputs, { recursive: true })
  return { body, outputs, card: `${body}.json` }
}

/** Where the session keeps a transcript that ran in `cwd`. */
export const coworkTranscript = (session, cwd, sessionId) =>
  path.join(
    session.body,
    '.claude',
    'projects',
    claudeFolder(cwd),
    `${sessionId}.jsonl`,
  )

/**
 * Writes a Cowork conversation `c` (Claude Code, run in the session's
 * `outputs` folder) from its rendered `rows`, and the session's card with
 * `card`'s keys beside `cliSessionId`; a `card` of null writes none, as
 * for a session whose card is gone. Returns the transcript's path.
 */
export function writeCowork(c, session, sessionId, rows, card) {
  const transcript = coworkTranscript(session, c.cwd, sessionId)
  put(
    c.ctx,
    'claude-desktop',
    'conversation',
    transcript,
    jsonl(rows),
    c.state.at,
  )
  c.files.push(transcript)
  if (card)
    put(
      c.ctx,
      'claude-desktop',
      'session-card',
      session.card,
      `${JSON.stringify({ cliSessionId: sessionId, ...card })}\n`,
      c.state.at,
    )
  return transcript
}
